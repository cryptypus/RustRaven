//! Network adapters and the connections of local processes.

use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    time::Instant,
};

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use windows::Win32::{
    Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, WIN32_ERROR},
    NetworkManagement::{
        IpHelper::{
            GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_MULTICAST,
            GetAdaptersAddresses, GetExtendedTcpTable, GetExtendedUdpTable, GetIfEntry2,
            IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211, IF_TYPE_SOFTWARE_LOOPBACK,
            IP_ADAPTER_ADDRESSES_LH, MIB_IF_ROW2, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID,
            MIB_UDP6ROW_OWNER_PID, MIB_UDPROW_OWNER_PID, TCP_TABLE_OWNER_PID_ALL,
            UDP_TABLE_OWNER_PID,
        },
        Ndis::IfOperStatusUp,
    },
    Networking::WinSock::{
        AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6, SOCKET_ADDRESS,
    },
};

use crate::PlatformError;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct NetworkAdapter {
    /// The name shown in Windows' settings, such as "Ethernet".
    pub name: String,
    pub description: String,
    pub kind: AdapterKind,
    pub connected: bool,
    pub addresses: Vec<String>,
    pub gateways: Vec<String>,
    pub dns_servers: Vec<String>,
    pub mac_address: Option<String>,
    #[ts(type = "number | null")]
    pub link_bits_per_second: Option<u64>,
    /// Since the previous read. `None` on the first one.
    pub received_bytes_per_second: Option<f64>,
    pub sent_bytes_per_second: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum AdapterKind {
    Ethernet,
    Wifi,
    /// Software such as a VPN.
    Virtual,
}

struct Traffic {
    at: Instant,
    received: u64,
    sent: u64,
}

#[derive(Default)]
pub(crate) struct AdapterMonitor {
    /// By the adapter's LUID.
    previous: HashMap<u64, Traffic>,
}

impl AdapterMonitor {
    /// Connected adapters, and physical ones even when they are not connected.
    pub(crate) fn read(&mut self) -> Result<Vec<NetworkAdapter>, PlatformError> {
        let buffer = adapter_buffer()?;
        let mut adapters = Vec::new();
        let mut next = buffer.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: Windows filled the buffer with a list that ends with a null pointer and
        // whose pointers all lead into the same buffer, which outlives this loop.
        while let Some(adapter) = unsafe { next.as_ref() } {
            next = adapter.Next;
            if let Some(adapter) = self.describe(adapter) {
                adapters.push(adapter);
            }
        }
        adapters.sort_by_key(|a| (!a.connected, a.kind == AdapterKind::Virtual));
        Ok(adapters)
    }

    fn describe(&mut self, adapter: &IP_ADAPTER_ADDRESSES_LH) -> Option<NetworkAdapter> {
        if adapter.IfType == IF_TYPE_SOFTWARE_LOOPBACK {
            return None;
        }
        let mut row = MIB_IF_ROW2 {
            InterfaceLuid: adapter.Luid,
            ..Default::default()
        };
        // SAFETY: `row` is writable and identifies the adapter by its LUID.
        let counted = unsafe { GetIfEntry2(&mut row) } == ERROR_SUCCESS;
        // The lowest bit is `HardwareInterface`.
        let hardware = counted && row.InterfaceAndOperStatusFlags._bitfield & 1 != 0;
        let connected = adapter.OperStatus == IfOperStatusUp;
        if !connected && !hardware {
            return None;
        }
        // SAFETY: every variant of this union is a 64-bit number.
        let luid = unsafe { adapter.Luid.Value };
        let (received, sent) = if counted && connected {
            self.rates(luid, row.InOctets, row.OutOctets)
        } else {
            (None, None)
        };

        let mac = &adapter.PhysicalAddress[..(adapter.PhysicalAddressLength as usize).min(8)];
        // Windows keeps the settings of the last connection.
        let current = |addresses| if connected { addresses } else { Vec::new() };
        // SAFETY: the names are null-terminated strings and the lists end with a null
        // pointer; all belong to the buffer `adapter` is borrowed from.
        unsafe {
            Some(NetworkAdapter {
                name: adapter.FriendlyName.to_string().unwrap_or_default(),
                description: adapter.Description.to_string().unwrap_or_default(),
                kind: match adapter.IfType {
                    _ if !hardware => AdapterKind::Virtual,
                    IF_TYPE_IEEE80211 => AdapterKind::Wifi,
                    IF_TYPE_ETHERNET_CSMACD => AdapterKind::Ethernet,
                    _ => AdapterKind::Virtual,
                },
                connected,
                addresses: current(list(adapter.FirstUnicastAddress, |a| (a.Next, a.Address))),
                gateways: current(list(adapter.FirstGatewayAddress, |a| (a.Next, a.Address))),
                dns_servers: current(list(adapter.FirstDnsServerAddress, |a| (a.Next, a.Address))),
                mac_address: (!mac.is_empty()).then(|| {
                    mac.iter()
                        .map(|b| format!("{b:02X}"))
                        .collect::<Vec<_>>()
                        .join(":")
                }),
                // Adapters without a link report all bits set.
                link_bits_per_second: Some(adapter.TransmitLinkSpeed)
                    .filter(|speed| connected && *speed != 0 && *speed != u64::MAX),
                received_bytes_per_second: received,
                sent_bytes_per_second: sent,
            })
        }
    }

    fn rates(&mut self, luid: u64, received: u64, sent: u64) -> (Option<f64>, Option<f64>) {
        let now = Traffic {
            at: Instant::now(),
            received,
            sent,
        };
        let Some(before) = self.previous.insert(luid, now) else {
            return (None, None);
        };
        let seconds = before.at.elapsed().as_secs_f64();
        // Counters start again from zero when an adapter is reset.
        let rate = |now: u64, before: u64| {
            now.checked_sub(before)
                .filter(|_| seconds > 0.0)
                .map(|bytes| bytes as f64 / seconds)
        };
        (rate(received, before.received), rate(sent, before.sent))
    }
}

fn error(operation: &'static str, code: WIN32_ERROR) -> PlatformError {
    PlatformError {
        operation,
        message: code.to_hresult().message(),
    }
}

fn adapter_buffer() -> Result<Vec<u64>, PlatformError> {
    let flags = GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST;
    let mut bytes = 16 * 1024u32;
    loop {
        let mut buffer = vec![0u64; (bytes as usize).div_ceil(8)];
        // SAFETY: `buffer` is writable for `bytes` bytes and aligned to eight.
        let status = WIN32_ERROR(unsafe {
            GetAdaptersAddresses(
                AF_UNSPEC.0.into(),
                flags,
                None,
                Some(buffer.as_mut_ptr().cast()),
                &mut bytes,
            )
        });
        match status {
            ERROR_SUCCESS => return Ok(buffer),
            // `bytes` now holds the size needed.
            ERROR_BUFFER_OVERFLOW => {}
            other => return Err(error("GetAdaptersAddresses", other)),
        }
    }
}

/// Windows lists `fec0:0:0:ffff::1` to `::3` as DNS servers when none are configured.
fn is_placeholder(ip: Ipv6Addr) -> bool {
    ip.segments()[..4] == [0xfec0, 0, 0, 0xffff]
}

/// Follows a linked list of addresses, leaving out IPv6 link-local and placeholder ones.
///
/// # Safety
/// `first` must be null or start a valid list that ends with a null pointer.
unsafe fn list<T>(first: *mut T, item: impl Fn(&T) -> (*mut T, SOCKET_ADDRESS)) -> Vec<String> {
    let mut addresses = Vec::new();
    let mut next = first;
    // SAFETY: guaranteed by the caller.
    while let Some(entry) = unsafe { next.as_ref() } {
        let (following, address) = item(entry);
        next = following;
        // SAFETY: Windows filled in the address together with the list.
        match unsafe { ip_address(&address) } {
            Some(IpAddr::V6(ip)) if ip.is_unicast_link_local() || is_placeholder(ip) => {}
            Some(ip) => addresses.push(ip.to_string()),
            None => {}
        }
    }
    addresses
}

/// # Safety
/// The socket address must be null or valid for its family.
unsafe fn ip_address(address: &SOCKET_ADDRESS) -> Option<IpAddr> {
    // SAFETY: guaranteed by the caller. The family says which structure it is.
    unsafe {
        match address.lpSockaddr.as_ref()?.sa_family {
            AF_INET => {
                let socket = address.lpSockaddr.cast::<SOCKADDR_IN>().read_unaligned();
                Some(Ipv4Addr::from(u32::from_be(socket.sin_addr.S_un.S_addr)).into())
            }
            AF_INET6 => {
                let socket = address.lpSockaddr.cast::<SOCKADDR_IN6>().read_unaligned();
                Some(Ipv6Addr::from(socket.sin6_addr.u.Byte).into())
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Connection {
    pub pid: u32,
    pub protocol: Protocol,
    pub local: Endpoint,
    /// `None` for UDP and for TCP ports that only wait for connections.
    pub remote: Option<Endpoint>,
    /// `None` for UDP, which has no connections.
    pub state: Option<TcpState>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Endpoint {
    pub address: String,
    pub port: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum Protocol {
    Tcp,
    Udp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TcpState {
    Listening,
    Connecting,
    Established,
    Closing,
}

/// The numbers are those of `MIB_TCP_STATE`.
fn tcp_state(state: u32) -> TcpState {
    match state {
        2 => TcpState::Listening,
        3 | 4 => TcpState::Connecting,
        5 => TcpState::Established,
        _ => TcpState::Closing,
    }
}

fn endpoint(address: impl Into<IpAddr>, port: u32) -> Endpoint {
    Endpoint {
        address: address.into().to_string(),
        // The port is in network byte order in the lower half.
        port: u16::from_be(port as u16),
    }
}

fn tcp(pid: u32, state: u32, local: Endpoint, remote: Endpoint) -> Connection {
    let state = tcp_state(state);
    Connection {
        pid,
        protocol: Protocol::Tcp,
        local,
        remote: (state != TcpState::Listening).then_some(remote),
        state: Some(state),
    }
}

fn udp(pid: u32, local: Endpoint) -> Connection {
    Connection {
        pid,
        protocol: Protocol::Udp,
        local,
        remote: None,
        state: None,
    }
}

/// Every TCP connection and UDP port with the process that owns it.
pub fn connections() -> Result<Vec<Connection>, PlatformError> {
    let v4 = |address: u32| Ipv4Addr::from(u32::from_be(address));
    let mut all = Vec::new();
    for row in rows::<MIB_TCPROW_OWNER_PID>("GetExtendedTcpTable", tcp_table(AF_INET.0))? {
        let local = endpoint(v4(row.dwLocalAddr), row.dwLocalPort);
        let remote = endpoint(v4(row.dwRemoteAddr), row.dwRemotePort);
        all.push(tcp(row.dwOwningPid, row.dwState, local, remote));
    }
    for row in rows::<MIB_TCP6ROW_OWNER_PID>("GetExtendedTcpTable", tcp_table(AF_INET6.0))? {
        let local = endpoint(Ipv6Addr::from(row.ucLocalAddr), row.dwLocalPort);
        let remote = endpoint(Ipv6Addr::from(row.ucRemoteAddr), row.dwRemotePort);
        all.push(tcp(row.dwOwningPid, row.dwState, local, remote));
    }
    for row in rows::<MIB_UDPROW_OWNER_PID>("GetExtendedUdpTable", udp_table(AF_INET.0))? {
        all.push(udp(
            row.dwOwningPid,
            endpoint(v4(row.dwLocalAddr), row.dwLocalPort),
        ));
    }
    for row in rows::<MIB_UDP6ROW_OWNER_PID>("GetExtendedUdpTable", udp_table(AF_INET6.0))? {
        let local = endpoint(Ipv6Addr::from(row.ucLocalAddr), row.dwLocalPort);
        all.push(udp(row.dwOwningPid, local));
    }
    Ok(all)
}

type Table = Box<dyn Fn(Option<*mut core::ffi::c_void>, &mut u32) -> u32>;

fn tcp_table(family: u16) -> Table {
    Box::new(move |buffer, bytes| {
        // SAFETY: `rows` passes a buffer that is writable for `bytes` bytes, or none.
        unsafe {
            GetExtendedTcpTable(
                buffer,
                bytes,
                false,
                family.into(),
                TCP_TABLE_OWNER_PID_ALL,
                0,
            )
        }
    })
}

fn udp_table(family: u16) -> Table {
    Box::new(move |buffer, bytes| {
        // SAFETY: as above.
        unsafe { GetExtendedUdpTable(buffer, bytes, false, family.into(), UDP_TABLE_OWNER_PID, 0) }
    })
}

/// Reads one of the `MIB_*TABLE_OWNER_PID` structures: a count followed by the rows.
fn rows<T: Copy>(operation: &'static str, read: Table) -> Result<Vec<T>, PlatformError> {
    const { assert!(align_of::<T>() == 4) };
    let mut bytes = 0u32;
    let mut buffer: Vec<u32> = Vec::new();
    let mut status = read(None, &mut bytes);
    while WIN32_ERROR(status) == ERROR_INSUFFICIENT_BUFFER {
        // Connections can open between two calls, so leave room for more.
        bytes += 4096;
        buffer.resize((bytes as usize).div_ceil(4), 0);
        status = read(Some(buffer.as_mut_ptr().cast()), &mut bytes);
    }
    if status != ERROR_SUCCESS.0 {
        return Err(error(operation, WIN32_ERROR(status)));
    }
    let Some((count, rest)) = buffer.split_first() else {
        return Ok(Vec::new());
    };
    let count = (*count as usize).min(size_of_val(rest) / size_of::<T>());
    // SAFETY: `count` rows fit in `rest`, which is aligned to four like every row type,
    // and rows consist only of integers.
    Ok(unsafe { std::slice::from_raw_parts(rest.as_ptr().cast::<T>(), count) }.to_vec())
}

#[cfg(test)]
mod tests {
    use std::net::{TcpListener, TcpStream, UdpSocket};

    use super::*;

    fn own() -> Vec<Connection> {
        let mut all = connections().unwrap();
        all.retain(|c| c.pid == std::process::id());
        all
    }

    #[test]
    fn sockets_of_this_process_are_listed() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let client = TcpStream::connect(address).unwrap();
        let udp = UdpSocket::bind("[::1]:0").unwrap();
        let own = own();

        let listening = own
            .iter()
            .find(|c| c.state == Some(TcpState::Listening))
            .unwrap();
        assert_eq!(
            (listening.local.port, &listening.remote),
            (address.port(), &None)
        );

        let local = client.local_addr().unwrap().port();
        let connected = own
            .iter()
            .find(|c| c.state == Some(TcpState::Established) && c.local.port == local)
            .unwrap();
        let remote = connected.remote.as_ref().unwrap();
        assert_eq!(
            (remote.address.as_str(), remote.port),
            ("127.0.0.1", address.port())
        );

        let port = udp.local_addr().unwrap().port();
        let udp = own
            .iter()
            .find(|c| c.protocol == Protocol::Udp && c.local.port == port);
        assert_eq!(udp.unwrap().local.address, "::1");
    }

    #[test]
    fn traffic_needs_two_reads_and_survives_a_reset_counter() {
        let mut monitor = AdapterMonitor::default();
        assert_eq!(monitor.rates(1, 100, 100), (None, None));
        std::thread::sleep(std::time::Duration::from_millis(5));
        let (received, sent) = monitor.rates(1, 200, 50);
        assert!(received.unwrap() > 0.0);
        assert_eq!(sent, None);
    }
}
