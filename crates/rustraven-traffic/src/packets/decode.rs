//! Reads the headers of a packet. Every length comes from the network, so nothing is
//! read without checking.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// One value within a packet, and which bytes it was read from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, rename = "PacketField")]
pub struct Field {
    pub name: String,
    pub value: String,
    pub start: u32,
    pub length: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, rename = "PacketLayer")]
pub struct Layer {
    pub name: String,
    pub start: u32,
    pub length: u32,
    pub fields: Vec<Field>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Decoded {
    pub layers: Vec<Layer>,
    /// The innermost protocol that was recognised.
    pub protocol: &'static str,
    pub info: String,
    pub source: Option<IpAddr>,
    pub destination: Option<IpAddr>,
    /// `tcp` or `udp`, with both ports.
    pub ports: Option<(&'static str, u16, u16)>,
    /// Name of the server, as the client sent it before encryption started.
    pub server_name: Option<String>,
}

/// Reads forward and never past the end.
struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let part = self.data.get(self.at..self.at.checked_add(length)?)?;
        self.at += length;
        Some(part)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_be_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Option<u32> {
        let b = self.take(4)?;
        Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
}

/// Collects the fields of one layer while reading it.
struct Build<'a> {
    reader: Reader<'a>,
    layer: Layer,
}

impl<'a> Build<'a> {
    fn new(name: &str, data: &'a [u8], start: usize) -> Self {
        Self {
            reader: Reader { data, at: start },
            layer: Layer {
                name: name.to_owned(),
                start: start as u32,
                length: 0,
                fields: Vec::new(),
            },
        }
    }

    /// Adds a field for the last `length` bytes that were read.
    fn field(&mut self, name: &str, value: impl ToString, length: usize) {
        self.layer.fields.push(Field {
            name: name.to_owned(),
            value: value.to_string(),
            start: self.reader.at.saturating_sub(length) as u32,
            length: length as u32,
        });
    }

    fn finish(mut self, into: &mut Decoded) -> usize {
        let end = self.reader.at.min(self.reader.data.len());
        self.layer.length = (end as u32).saturating_sub(self.layer.start);
        into.layers.push(self.layer);
        end
    }
}

pub(crate) fn decode(data: &[u8], ethernet: bool) -> Decoded {
    let mut decoded = Decoded {
        protocol: "Unknown",
        ..Decoded::default()
    };
    // A packet that ends early keeps the layers read so far.
    let complete = if ethernet {
        read_ethernet(data, &mut decoded)
    } else {
        read_ip(data, 0, &mut decoded)
    };
    if complete.is_none() && decoded.info.is_empty() {
        decoded.info = "Incomplete packet".to_owned();
    }
    decoded
}

fn mac(bytes: &[u8]) -> String {
    let parts: Vec<_> = bytes.iter().map(|b| format!("{b:02x}")).collect();
    parts.join(":")
}

fn read_ethernet(data: &[u8], out: &mut Decoded) -> Option<()> {
    out.protocol = "Ethernet";
    let mut b = Build::new("Ethernet", data, 0);
    let to = mac(b.reader.take(6)?);
    b.field("Destination", &to, 6);
    let from = mac(b.reader.take(6)?);
    b.field("Source", &from, 6);
    out.info = format!("{from} to {to}");
    let mut kind = b.reader.u16()?;
    while matches!(kind, 0x8100 | 0x88a8) {
        let tag = b.reader.u16()?;
        b.field("VLAN", tag & 0xfff, 2);
        kind = b.reader.u16()?;
    }
    b.field("Type", format!("0x{kind:04x}"), 2);
    let next = b.finish(out);
    match kind {
        0x0800 | 0x86dd => read_ip(data, next, out),
        0x0806 => read_arp(data, next, out),
        0x88cc => {
            out.protocol = "LLDP";
            Some(())
        }
        _ => {
            out.info = format!("Type 0x{kind:04x}, {from} to {to}");
            Some(())
        }
    }
}

fn v4(bytes: &[u8]) -> Option<Ipv4Addr> {
    <[u8; 4]>::try_from(bytes).ok().map(Ipv4Addr::from)
}

fn v6(bytes: &[u8]) -> Option<Ipv6Addr> {
    <[u8; 16]>::try_from(bytes).ok().map(Ipv6Addr::from)
}

fn read_arp(data: &[u8], start: usize, out: &mut Decoded) -> Option<()> {
    out.protocol = "ARP";
    let mut b = Build::new("ARP", data, start);
    b.reader.take(6)?;
    let operation = b.reader.u16()?;
    b.field("Operation", operation, 2);
    let sender_mac = mac(b.reader.take(6)?);
    b.field("Sender MAC", &sender_mac, 6);
    let sender = v4(b.reader.take(4)?)?;
    b.field("Sender address", sender, 4);
    b.reader.take(6)?;
    let target = v4(b.reader.take(4)?)?;
    b.field("Target address", target, 4);
    out.source = Some(sender.into());
    out.destination = Some(target.into());
    out.info = match operation {
        1 => format!("Who has {target}?"),
        2 => format!("{sender} is at {sender_mac}"),
        other => format!("Operation {other}"),
    };
    b.finish(out);
    Some(())
}

fn read_ip(data: &[u8], start: usize, out: &mut Decoded) -> Option<()> {
    match data.get(start)? >> 4 {
        4 => read_ipv4(data, start, out),
        6 => read_ipv6(data, start, out),
        _ => None,
    }
}

fn read_ipv4(data: &[u8], start: usize, out: &mut Decoded) -> Option<()> {
    out.protocol = "IPv4";
    let mut b = Build::new("IPv4", data, start);
    let header = usize::from(b.reader.u8()? & 0xf) * 4;
    b.field("Header length", format!("{header} bytes"), 1);
    b.reader.u8()?;
    let total = b.reader.u16()?;
    b.field("Total length", format!("{total} bytes"), 2);
    let id = b.reader.u16()?;
    b.field("Identification", id, 2);
    let fragment = b.reader.u16()?;
    let flags = [(0x4000, "do not fragment"), (0x2000, "more fragments")];
    b.field("Flags", names(fragment.into(), &flags), 2);
    let offset = (fragment & 0x1fff) * 8;
    b.field("Fragment offset", offset, 2);
    let ttl = b.reader.u8()?;
    b.field("Time to live", ttl, 1);
    let protocol = b.reader.u8()?;
    b.field("Protocol", protocol_name(protocol), 1);
    let checksum = b.reader.u16()?;
    b.field("Checksum", format!("0x{checksum:04x}"), 2);
    let source = v4(b.reader.take(4)?)?;
    b.field("Source", source, 4);
    let destination = v4(b.reader.take(4)?)?;
    b.field("Destination", destination, 4);
    b.reader.take(header.checked_sub(20)?)?;
    out.source = Some(source.into());
    out.destination = Some(destination.into());
    let next = b.finish(out);
    if offset > 0 {
        out.info = format!("Fragment at {offset} of {}", protocol_name(protocol));
        return Some(());
    }
    // Ethernet pads short packets, so the end comes from the header. Network cards may
    // join packets and leave the length empty.
    let end = match usize::from(total) {
        0 => data.len(),
        total => data.len().min(start + total),
    };
    read_transport(data.get(..end)?, next, protocol, out)
}

fn read_ipv6(data: &[u8], start: usize, out: &mut Decoded) -> Option<()> {
    out.protocol = "IPv6";
    let mut b = Build::new("IPv6", data, start);
    b.reader.u32()?;
    let length = b.reader.u16()?;
    b.field("Payload length", format!("{length} bytes"), 2);
    let mut protocol = b.reader.u8()?;
    b.field("Next header", protocol_name(protocol), 1);
    let hops = b.reader.u8()?;
    b.field("Hop limit", hops, 1);
    let source = v6(b.reader.take(16)?)?;
    b.field("Source", source, 16);
    let destination = v6(b.reader.take(16)?)?;
    b.field("Destination", destination, 16);
    out.source = Some(source.into());
    out.destination = Some(destination.into());
    while matches!(protocol, 0 | 43 | 44 | 60) {
        let fragment = protocol == 44;
        protocol = b.reader.u8()?;
        let size = b.reader.u8()?;
        if fragment {
            let offset = b.reader.u16()? & 0xfff8;
            b.reader.take(4)?;
            b.field("Fragment offset", offset, 6);
            if offset > 0 {
                b.finish(out);
                out.info = format!("Fragment at {offset} of {}", protocol_name(protocol));
                return Some(());
            }
        } else {
            b.reader.take(usize::from(size) * 8 + 6)?;
            b.field(
                "Extension header",
                protocol_name(protocol),
                usize::from(size) * 8 + 8,
            );
        }
    }
    let next = b.finish(out);
    let end = match usize::from(length) {
        0 => data.len(),
        length => data.len().min(start + 40 + length),
    };
    read_transport(data.get(..end)?, next, protocol, out)
}

fn protocol_name(number: u8) -> String {
    let name = match number {
        0 => "Hop-by-hop options",
        1 => "ICMP",
        2 => "IGMP",
        6 => "TCP",
        17 => "UDP",
        43 => "Routing",
        44 => "Fragment",
        47 => "GRE",
        50 => "ESP",
        51 => "AH",
        58 => "ICMPv6",
        59 => "None",
        60 => "Destination options",
        132 => "SCTP",
        other => return format!("Protocol {other}"),
    };
    name.to_owned()
}

fn names(flags: u32, known: &[(u32, &str)]) -> String {
    let set: Vec<_> = known
        .iter()
        .filter(|(bit, _)| flags & bit != 0)
        .map(|(_, name)| *name)
        .collect();
    if set.is_empty() {
        "none".to_owned()
    } else {
        set.join(", ")
    }
}

fn read_transport(data: &[u8], start: usize, protocol: u8, out: &mut Decoded) -> Option<()> {
    match protocol {
        6 => read_tcp(data, start, out),
        17 => read_udp(data, start, out),
        1 | 58 => read_icmp(data, start, protocol == 58, out),
        other => {
            out.info = protocol_name(other);
            match other {
                50 => {
                    out.protocol = "ESP";
                    out.info = "Encrypted by IPsec".to_owned();
                }
                2 => out.protocol = "IGMP",
                _ => {}
            }
            Some(())
        }
    }
}

const TCP_FLAGS: [(u32, &str); 6] = [
    (0x02, "SYN"),
    (0x10, "ACK"),
    (0x08, "PSH"),
    (0x01, "FIN"),
    (0x04, "RST"),
    (0x20, "URG"),
];

fn read_tcp(data: &[u8], start: usize, out: &mut Decoded) -> Option<()> {
    out.protocol = "TCP";
    let mut b = Build::new("TCP", data, start);
    let source = b.reader.u16()?;
    b.field("Source port", source, 2);
    let destination = b.reader.u16()?;
    b.field("Destination port", destination, 2);
    out.ports = Some(("tcp", source, destination));
    let sequence = b.reader.u32()?;
    b.field("Sequence number", sequence, 4);
    let acknowledged = b.reader.u32()?;
    b.field("Acknowledged", acknowledged, 4);
    let offset = usize::from(b.reader.u8()? >> 4) * 4;
    b.field("Header length", format!("{offset} bytes"), 1);
    let flags = names(b.reader.u8()?.into(), &TCP_FLAGS);
    b.field("Flags", &flags, 1);
    let window = b.reader.u16()?;
    b.field("Window", window, 2);
    let checksum = b.reader.u16()?;
    b.field("Checksum", format!("0x{checksum:04x}"), 2);
    b.reader.u16()?;
    b.reader.take(offset.checked_sub(20)?)?;
    let next = b.finish(out);
    let payload = data.get(next..)?;
    out.info = match payload.len() {
        0 => flags,
        length => format!("{flags}, {length} bytes"),
    };
    if payload.is_empty() {
        return Some(());
    }
    if payload.len() > 5 && matches!(payload[0], 20..=23) && payload[1] == 3 {
        read_tls(data, next, out);
    } else if is_http(payload) {
        read_http(data, next, out);
    } else if source == 53 || destination == 53 {
        read_dns(data, next + 2, "DNS", out);
    }
    Some(())
}

fn read_udp(data: &[u8], start: usize, out: &mut Decoded) -> Option<()> {
    out.protocol = "UDP";
    let mut b = Build::new("UDP", data, start);
    let source = b.reader.u16()?;
    b.field("Source port", source, 2);
    let destination = b.reader.u16()?;
    b.field("Destination port", destination, 2);
    out.ports = Some(("udp", source, destination));
    let length = b.reader.u16()?;
    b.field("Length", format!("{length} bytes"), 2);
    let checksum = b.reader.u16()?;
    b.field("Checksum", format!("0x{checksum:04x}"), 2);
    let next = b.finish(out);
    let payload = data.get(next..)?;
    out.info = format!("{} bytes", payload.len());
    let either = |port| source == port || destination == port;
    if either(53) {
        read_dns(data, next, "DNS", out);
    } else if either(5353) {
        read_dns(data, next, "mDNS", out);
    } else if either(5355) {
        read_dns(data, next, "LLMNR", out);
    } else if either(443) && payload.first().is_some_and(|b| b & 0x40 != 0) {
        read_quic(data, next, out);
    } else if let Some((name, info)) = [
        (67, "DHCP", "Address assignment"),
        (68, "DHCP", "Address assignment"),
        (547, "DHCPv6", "Address assignment"),
        (123, "NTP", "Time synchronisation"),
        (1900, "SSDP", "Device discovery"),
        (137, "NetBIOS", "Name service"),
        (138, "NetBIOS", "Datagram"),
        (3702, "WS-Discovery", "Device discovery"),
        (41641, "WireGuard", "Encrypted VPN data"),
        (51820, "WireGuard", "Encrypted VPN data"),
    ]
    .iter()
    .find(|(port, ..)| either(*port))
    .map(|(_, name, info)| (*name, *info))
    {
        out.protocol = name;
        out.info = format!("{info}, {} bytes", payload.len());
    }
    Some(())
}

fn read_icmp(data: &[u8], start: usize, six: bool, out: &mut Decoded) -> Option<()> {
    out.protocol = if six { "ICMPv6" } else { "ICMP" };
    let mut b = Build::new(out.protocol, data, start);
    let kind = b.reader.u8()?;
    b.field("Type", kind, 1);
    let code = b.reader.u8()?;
    b.field("Code", code, 1);
    let checksum = b.reader.u16()?;
    b.field("Checksum", format!("0x{checksum:04x}"), 2);
    out.info = match (six, kind) {
        (false, 0) | (true, 129) => "Ping reply",
        (false, 8) | (true, 128) => "Ping request",
        (false, 3) | (true, 1) => "Destination unreachable",
        (false, 11) | (true, 3) => "Time exceeded",
        (true, 2) => "Packet too big",
        (true, 133) => "Router solicitation",
        (true, 134) => "Router advertisement",
        (true, 135) => "Neighbor solicitation",
        (true, 136) => "Neighbor advertisement",
        _ => "",
    }
    .to_owned();
    if out.info.is_empty() {
        out.info = format!("Type {kind}, code {code}");
    }
    b.finish(out);
    Some(())
}

fn is_http(payload: &[u8]) -> bool {
    const STARTS: [&[u8]; 9] = [
        b"GET ",
        b"POST ",
        b"PUT ",
        b"HEAD ",
        b"DELETE ",
        b"OPTIONS ",
        b"PATCH ",
        b"CONNECT ",
        b"HTTP/1.",
    ];
    STARTS.iter().any(|start| payload.starts_with(start))
}

/// Shows the first line and headers of an unencrypted message.
fn read_http(data: &[u8], start: usize, out: &mut Decoded) -> Option<()> {
    out.protocol = "HTTP";
    let mut b = Build::new("HTTP", data, start);
    let mut first = true;
    loop {
        let rest = data.get(b.reader.at..)?;
        let Some(length) = rest.iter().position(|c| *c == b'\n') else {
            break;
        };
        let line = String::from_utf8_lossy(b.reader.take(length + 1)?)
            .trim_end()
            .to_owned();
        if line.is_empty() {
            break;
        }
        if first {
            out.info.clone_from(&line);
            b.field("First line", line, length + 1);
            first = false;
        } else if let Some((name, value)) = line.split_once(':') {
            b.field(name, value.trim(), length + 1);
        }
    }
    b.finish(out);
    Some(())
}

fn tls_version(version: u16) -> String {
    match version {
        0x0301 => "TLS 1.0".to_owned(),
        0x0302 => "TLS 1.1".to_owned(),
        0x0303 => "TLS 1.2".to_owned(),
        0x0304 => "TLS 1.3".to_owned(),
        other => format!("0x{other:04x}"),
    }
}

fn read_tls(data: &[u8], start: usize, out: &mut Decoded) -> Option<()> {
    out.protocol = "TLS";
    let mut b = Build::new("TLS", data, start);
    let kind = b.reader.u8()?;
    let name = match kind {
        20 => "Change of keys",
        21 => "Alert",
        22 => "Handshake",
        _ => "Encrypted data",
    };
    b.field("Record", name, 1);
    let version = b.reader.u16()?;
    b.field("Record version", tls_version(version), 2);
    let length = b.reader.u16()?;
    b.field("Length", format!("{length} bytes"), 2);
    out.info = format!("{name}, {length} bytes");
    if kind == 22 {
        let handshake = b.reader.u8()?;
        let name = match handshake {
            1 => "Client hello",
            2 => "Server hello",
            4 => "Session ticket",
            11 => "Certificate",
            _ => "Encrypted handshake",
        };
        b.field("Handshake", name, 1);
        out.info = name.to_owned();
        if matches!(handshake, 1 | 2) {
            read_hello(&mut b, handshake == 1, out);
        }
    }
    b.finish(out);
    Some(())
}

/// The part of a handshake that is always readable.
fn read_hello(b: &mut Build, client: bool, out: &mut Decoded) -> Option<()> {
    b.reader.take(3)?;
    let mut version = b.reader.u16()?;
    b.reader.take(32)?;
    let session = b.reader.u8()?;
    b.reader.take(session.into())?;
    if client {
        let ciphers = b.reader.u16()?;
        b.reader.take(ciphers.into())?;
        b.field("Ciphers offered", ciphers / 2, ciphers.into());
        let methods = b.reader.u8()?;
        b.reader.take(methods.into())?;
    } else {
        let cipher = b.reader.u16()?;
        b.field("Cipher", format!("0x{cipher:04x}"), 2);
        b.reader.u8()?;
    }
    let end = usize::from(b.reader.u16()?) + b.reader.at;
    while b.reader.at < end {
        let kind = b.reader.u16()?;
        let length = usize::from(b.reader.u16()?);
        let value = b.reader.take(length)?;
        let mut inner = Reader { data: value, at: 0 };
        match kind {
            0 if client => {
                inner.take(3)?;
                let length = inner.u16()?;
                let name = String::from_utf8_lossy(inner.take(length.into())?).into_owned();
                b.field("Server name", &name, length.into());
                out.info = format!("Client hello to {name}");
                out.server_name = Some(name);
            }
            16 => {
                inner.u16()?;
                let mut offered = Vec::new();
                while let Some(size) = inner.u8() {
                    let name = inner.take(size.into())?;
                    offered.push(String::from_utf8_lossy(name).into_owned());
                }
                b.field("Application protocol", offered.join(", "), length);
            }
            43 if !client => version = inner.u16()?,
            43 => {
                inner.u8()?;
                while let Some(offered) = inner.u16() {
                    // Clients mix in meaningless values, which end in `a` twice.
                    if offered & 0x0f0f != 0x0a0a {
                        version = version.max(offered);
                    }
                }
            }
            _ => {}
        }
    }
    b.field("Version", tls_version(version), 0);
    Some(())
}

fn read_quic(data: &[u8], start: usize, out: &mut Decoded) -> Option<()> {
    out.protocol = "QUIC";
    let mut b = Build::new("QUIC", data, start);
    let first = b.reader.u8()?;
    if first & 0x80 == 0 {
        b.field("Header", "Short", 1);
        out.info = format!("Encrypted data, {} bytes", data.len() - start);
    } else {
        b.field("Header", "Long", 1);
        let version = b.reader.u32()?;
        b.field("Version", format!("0x{version:08x}"), 4);
        out.info = format!("Connection setup, {} bytes", data.len() - start);
    }
    b.finish(out);
    Some(())
}

/// Reads a name, following at most a few references within the message.
fn dns_name(reader: &mut Reader, message: usize) -> Option<String> {
    let mut name = String::new();
    let mut jumps = 0;
    let mut other = None;
    loop {
        let current: &mut Reader = other.as_mut().unwrap_or(reader);
        let length = current.u8()?;
        match length {
            0 => break,
            1..=63 => {
                if !name.is_empty() {
                    name.push('.');
                }
                name += &String::from_utf8_lossy(current.take(length.into())?);
                if name.len() > 1_024 {
                    return None;
                }
            }
            192.. => {
                jumps += 1;
                if jumps > 16 {
                    return None;
                }
                let target = usize::from(length & 0x3f) << 8 | usize::from(current.u8()?);
                let data = current.data;
                other = Some(Reader {
                    data,
                    at: message + target,
                });
            }
            _ => return None,
        }
    }
    Some(name)
}

fn dns_type(kind: u16) -> String {
    let name = match kind {
        1 => "A",
        2 => "NS",
        5 => "CNAME",
        6 => "SOA",
        12 => "PTR",
        15 => "MX",
        16 => "TXT",
        28 => "AAAA",
        33 => "SRV",
        64 => "SVCB",
        65 => "HTTPS",
        255 => "any",
        other => return format!("type {other}"),
    };
    name.to_owned()
}

fn read_dns(data: &[u8], start: usize, name: &'static str, out: &mut Decoded) -> Option<()> {
    let mut b = Build::new(name, data, start);
    let id = b.reader.u16()?;
    b.field("Identifier", format!("0x{id:04x}"), 2);
    let flags = b.reader.u16()?;
    let response = flags & 0x8000 != 0;
    b.field("Message", if response { "Answer" } else { "Question" }, 2);
    let questions = b.reader.u16()?;
    let answers = b.reader.u16()?;
    b.reader.u32()?;
    out.protocol = name;
    let mut asked = Vec::new();
    for _ in 0..questions.min(16) {
        let before = b.reader.at;
        let name = dns_name(&mut b.reader, start)?;
        let kind = dns_type(b.reader.u16()?);
        b.reader.u16()?;
        asked.push(format!("{kind} {name}"));
        let length = b.reader.at - before;
        b.field("Question", format!("{kind} {name}"), length);
    }
    out.info = format!("Looks up {}", asked.join(", "));
    if response {
        let mut found = Vec::new();
        for _ in 0..answers.min(64) {
            let before = b.reader.at;
            let Some(name) = dns_name(&mut b.reader, start) else {
                break;
            };
            let kind = b.reader.u16()?;
            b.reader.take(6)?;
            let length = usize::from(b.reader.u16()?);
            let at = b.reader.at;
            let value = b.reader.take(length)?;
            let value = match kind {
                1 => v4(value)?.to_string(),
                28 => v6(value)?.to_string(),
                2 | 5 | 12 => dns_name(&mut Reader { data, at }, start)?,
                _ => format!("{length} bytes"),
            };
            found.push(value.clone());
            let length = b.reader.at - before;
            b.field(
                "Answer",
                format!("{} {name}: {value}", dns_type(kind)),
                length,
            );
        }
        let result = match flags & 0xf {
            0 if found.is_empty() => "no answer".to_owned(),
            0 => found.join(", "),
            3 => "does not exist".to_owned(),
            other => format!("error {other}"),
        };
        out.info = match asked.is_empty() {
            true => format!("Announces {result}"),
            false => format!("{}: {result}", asked.join(", ")),
        };
    }
    b.finish(out);
    Some(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn ethernet(kind: u16, payload: &[u8]) -> Vec<u8> {
        let mut packet = vec![2, 0, 0, 0, 0, 1, 2, 0, 0, 0, 0, 2];
        packet.extend(kind.to_be_bytes());
        packet.extend(payload);
        packet
    }

    pub(crate) fn ipv4(protocol: u8, payload: &[u8]) -> Vec<u8> {
        let total = (20 + payload.len()) as u16;
        let mut packet = vec![0x45, 0];
        packet.extend(total.to_be_bytes());
        packet.extend([0, 1, 0x40, 0, 64, protocol, 0, 0]);
        packet.extend([192, 0, 2, 1, 198, 51, 100, 2]);
        packet.extend(payload);
        ethernet(0x0800, &packet)
    }

    pub(crate) fn tcp(source: u16, destination: u16, flags: u8, payload: &[u8]) -> Vec<u8> {
        let mut segment = Vec::new();
        segment.extend(source.to_be_bytes());
        segment.extend(destination.to_be_bytes());
        segment.extend([0, 0, 0, 1, 0, 0, 0, 2, 0x50, flags, 1, 0, 0, 0, 0, 0]);
        segment.extend(payload);
        ipv4(6, &segment)
    }

    pub(crate) fn udp(source: u16, destination: u16, payload: &[u8]) -> Vec<u8> {
        let mut datagram = Vec::new();
        datagram.extend(source.to_be_bytes());
        datagram.extend(destination.to_be_bytes());
        datagram.extend((8 + payload.len() as u16).to_be_bytes());
        datagram.extend([0, 0]);
        datagram.extend(payload);
        ipv4(17, &datagram)
    }

    pub(crate) fn client_hello(name: &str) -> Vec<u8> {
        let name = name.as_bytes();
        let mut extension = vec![0, 0];
        extension.extend((name.len() as u16 + 5).to_be_bytes());
        extension.extend((name.len() as u16 + 3).to_be_bytes());
        extension.push(0);
        extension.extend((name.len() as u16).to_be_bytes());
        extension.extend(name);
        extension.extend([0, 43, 0, 5, 4, 0x0a, 0x0a, 3, 4]);
        let mut hello = vec![3, 3];
        hello.extend([7; 32]);
        hello.extend([0, 0, 2, 0x13, 1, 1, 0]);
        hello.extend((extension.len() as u16).to_be_bytes());
        hello.extend(extension);
        let mut record = vec![22, 3, 1];
        record.extend((hello.len() as u16 + 4).to_be_bytes());
        record.extend([1, 0]);
        record.extend((hello.len() as u16).to_be_bytes());
        record.extend(hello);
        record
    }

    const DNS_ANSWER: &[u8] = &[
        0x12, 0x34, 0x81, 0x80, 0, 1, 0, 1, 0, 0, 0, 0, 7, b'e', b'x', b'a', b'm', b'p', b'l',
        b'e', 3, b'c', b'o', b'm', 0, 0, 1, 0, 1, 0xc0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 192, 0,
        2, 80,
    ];

    fn value<'a>(decoded: &'a Decoded, layer: &str, field: &str) -> Option<&'a str> {
        let layer = decoded.layers.iter().find(|l| l.name == layer)?;
        let field = layer.fields.iter().find(|f| f.name == field)?;
        Some(&field.value)
    }

    #[test]
    fn names_the_server_of_an_encrypted_connection() {
        let packet = tcp(50_000, 443, 0x18, &client_hello("www.example.com"));
        let decoded = decode(&packet, true);
        assert_eq!(decoded.protocol, "TLS");
        assert_eq!(decoded.info, "Client hello to www.example.com");
        assert_eq!(value(&decoded, "TLS", "Version"), Some("TLS 1.3"));
        assert_eq!(decoded.ports, Some(("tcp", 50_000, 443)));
        let layers: Vec<_> = decoded.layers.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(layers, ["Ethernet", "IPv4", "TCP", "TLS"]);
    }

    #[test]
    fn reads_plain_protocols() {
        let request = b"GET /a HTTP/1.1\r\nHost: example.com\r\n\r\nbody";
        let http = decode(&tcp(50_000, 80, 0x18, request), true);
        assert_eq!((http.protocol, &*http.info), ("HTTP", "GET /a HTTP/1.1"));
        assert_eq!(value(&http, "HTTP", "Host"), Some("example.com"));

        let dns = decode(&udp(53, 50_000, DNS_ANSWER), true);
        assert_eq!(dns.info, "A example.com: 192.0.2.80");

        let syn = decode(&tcp(50_000, 80, 0x02, b""), true);
        assert_eq!((syn.protocol, &*syn.info), ("TCP", "SYN"));

        // Without an Ethernet header, as on VPN interfaces.
        let ping = decode(&ipv4(1, &[8, 0, 0, 0])[14..], false);
        assert_eq!((ping.protocol, &*ping.info), ("ICMP", "Ping request"));
    }

    #[test]
    fn a_field_points_at_its_bytes() {
        let packet = tcp(50_000, 443, 0x02, b"");
        let decoded = decode(&packet, true);
        let tcp = &decoded.layers[2];
        let port = &tcp.fields[1];
        let at = port.start as usize;
        assert_eq!(packet[at..at + port.length as usize], 443_u16.to_be_bytes());
    }

    #[test]
    fn damaged_packets_never_panic() {
        let packets = [
            tcp(1, 443, 0x18, &client_hello("a.example")),
            udp(53, 1, DNS_ANSWER),
            tcp(1, 80, 0x18, b"GET / HTTP/1.1\r\nA: b\r\n"),
            udp(443, 1, &[0xc0, 0, 0, 0, 1, 9]),
            ethernet(0x86dd, &[0x60; 80]),
            ethernet(0x0806, &[1; 28]),
        ];
        let mut seed = 7_u32;
        for packet in packets {
            for end in 0..packet.len() {
                decode(&packet[..end], true);
                decode(&packet[end..], false);
            }
            for _ in 0..4_000 {
                let mut damaged = packet.clone();
                for _ in 0..3 {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let at = (seed >> 8) as usize % damaged.len();
                    damaged[at] = seed as u8;
                }
                decode(&damaged, true);
            }
        }
        // A name that refers to itself.
        let mut looped = DNS_ANSWER.to_vec();
        looped.splice(12..14, [0xc0, 12]);
        decode(&udp(53, 1, &looped), true);
    }
}
