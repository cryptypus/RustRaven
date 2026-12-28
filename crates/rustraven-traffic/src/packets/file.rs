//! Capture files in the pcapng format, which Wireshark and other tools can open.
//! <https://ietf-opsawg-wg.github.io/draft-ietf-opsawg-pcap/draft-ietf-opsawg-pcapng.html>

use std::{
    fs::File,
    io::{self, BufWriter, Read, Seek, SeekFrom, Write},
    path::Path,
};

const SECTION: u32 = 0x0a0d_0d0a;
const INTERFACE: u32 = 1;
const PACKET: u32 = 6;
const BYTE_ORDER: u32 = 0x1a2b_3c4d;
const LINK_ETHERNET: u16 = 1;
const LINK_RAW_IP: u16 = 101;
const LARGEST_BLOCK: u32 = 1024 * 1024;

const OPTION_COMMENT: u16 = 1;
const OPTION_NAME: u16 = 2;
const OPTION_FLAGS: u16 = 2;

/// A packet within a capture file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stored {
    pub interface: u32,
    pub micros: i64,
    pub outgoing: bool,
    pub ethernet: bool,
    /// Where the bytes are in the file.
    pub offset: u64,
    pub length: u32,
}

pub(crate) struct Writer {
    file: BufWriter<File>,
    position: u64,
    interfaces: Vec<bool>,
}

fn option(body: &mut Vec<u8>, code: u16, value: &[u8]) {
    body.extend(code.to_le_bytes());
    body.extend((value.len() as u16).to_le_bytes());
    body.extend(value);
    body.resize(body.len().next_multiple_of(4), 0);
}

impl Writer {
    pub(crate) fn create(path: &Path) -> io::Result<Self> {
        let mut writer = Self {
            file: BufWriter::with_capacity(256 * 1024, File::create_new(path)?),
            position: 0,
            interfaces: Vec::new(),
        };
        let mut body = Vec::new();
        body.extend(BYTE_ORDER.to_le_bytes());
        body.extend([1, 0, 0, 0]);
        body.extend(u64::MAX.to_le_bytes());
        writer.block(SECTION, &body)?;
        Ok(writer)
    }

    fn block(&mut self, kind: u32, body: &[u8]) -> io::Result<()> {
        let length = (12 + body.len()) as u32;
        self.file.write_all(&kind.to_le_bytes())?;
        self.file.write_all(&length.to_le_bytes())?;
        self.file.write_all(body)?;
        self.file.write_all(&length.to_le_bytes())?;
        self.position += u64::from(length);
        Ok(())
    }

    /// Returns the number that packets refer to.
    pub(crate) fn interface(&mut self, name: &str, ethernet: bool) -> io::Result<u32> {
        let link = if ethernet { LINK_ETHERNET } else { LINK_RAW_IP };
        let mut body = Vec::new();
        body.extend(link.to_le_bytes());
        body.extend([0; 6]);
        option(&mut body, OPTION_NAME, name.as_bytes());
        option(&mut body, 0, &[]);
        self.block(INTERFACE, &body)?;
        self.interfaces.push(ethernet);
        Ok(self.interfaces.len() as u32 - 1)
    }

    pub(crate) fn packet(
        &mut self,
        interface: u32,
        micros: i64,
        outgoing: bool,
        data: &[u8],
        comment: Option<&str>,
    ) -> io::Result<Stored> {
        let time = micros.max(0) as u64;
        let mut body = Vec::with_capacity(data.len() + 40);
        body.extend(interface.to_le_bytes());
        body.extend(((time >> 32) as u32).to_le_bytes());
        body.extend((time as u32).to_le_bytes());
        body.extend((data.len() as u32).to_le_bytes());
        body.extend((data.len() as u32).to_le_bytes());
        let offset = self.position + 8 + body.len() as u64;
        body.extend(data);
        body.resize(body.len().next_multiple_of(4), 0);
        let direction: u32 = if outgoing { 2 } else { 1 };
        option(&mut body, OPTION_FLAGS, &direction.to_le_bytes());
        if let Some(comment) = comment {
            option(&mut body, OPTION_COMMENT, comment.as_bytes());
        }
        option(&mut body, 0, &[]);
        self.block(PACKET, &body)?;
        Ok(Stored {
            interface,
            micros,
            outgoing,
            ethernet: self
                .interfaces
                .get(interface as usize)
                .copied()
                .unwrap_or(true),
            offset,
            length: data.len() as u32,
        })
    }

    pub(crate) fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }

    pub(crate) fn size(&self) -> u64 {
        self.position
    }
}

/// Reads back a file that RustRaven wrote. A file that was cut off, for example by a power
/// failure, is read up to that point.
pub(crate) fn read(
    path: &Path,
    mut packet: impl FnMut(Stored, &[u8], Option<&str>),
) -> io::Result<Vec<String>> {
    let mut file = io::BufReader::with_capacity(1024 * 1024, File::open(path)?);
    let mut interfaces: Vec<(String, bool)> = Vec::new();
    let mut position = 0;
    let mut header = [0; 8];
    let mut block = Vec::new();
    while file.read_exact(&mut header).is_ok() {
        let word = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        let (kind, length) = (word(&header), word(&header[4..]));
        if !(12..=LARGEST_BLOCK).contains(&length) || length % 4 != 0 {
            break;
        }
        block.resize(length as usize - 8, 0);
        if file.read_exact(&mut block).is_err() {
            break;
        }
        let body = &block[..block.len() - 4];
        match kind {
            SECTION if body.len() >= 4 && word(body) != BYTE_ORDER => {
                return Err(io::Error::other("the file has an unknown format"));
            }
            INTERFACE if body.len() >= 12 => {
                let ethernet = u16::from_le_bytes([body[0], body[1]]) == LINK_ETHERNET;
                let size = usize::from(u16::from_le_bytes([body[10], body[11]]));
                let name = body.get(12..12 + size).unwrap_or_default();
                interfaces.push((String::from_utf8_lossy(name).into_owned(), ethernet));
            }
            PACKET if body.len() >= 20 => {
                let interface = word(body);
                let size = word(&body[12..]) as usize;
                let (Some(data), Some((_, ethernet))) =
                    (body.get(20..20 + size), interfaces.get(interface as usize))
                else {
                    break;
                };
                let options = body.get((20 + size).next_multiple_of(4)..);
                let flags = options.and_then(|o| o.get(4)).copied();
                // The comment, if there is one, follows the flags.
                let comment = options.and_then(|o| {
                    let code = u16::from_le_bytes([*o.get(8)?, *o.get(9)?]);
                    let size = usize::from(u16::from_le_bytes([*o.get(10)?, *o.get(11)?]));
                    let text = o.get(12..12 + size)?;
                    (code == OPTION_COMMENT).then(|| std::str::from_utf8(text).ok())?
                });
                let time = u64::from(word(&body[4..])) << 32 | u64::from(word(&body[8..]));
                let stored = Stored {
                    interface,
                    micros: time as i64,
                    outgoing: flags.is_some_and(|f| f & 3 == 2),
                    ethernet: *ethernet,
                    offset: position + 28,
                    length: size as u32,
                };
                packet(stored, data, comment);
            }
            _ => {}
        }
        position += u64::from(length);
    }
    Ok(interfaces.into_iter().map(|(name, _)| name).collect())
}

pub(crate) fn read_bytes(path: &Path, stored: &Stored) -> io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(stored.offset))?;
    let mut data = vec![0; stored.length as usize];
    file.read_exact(&mut data)?;
    Ok(data)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_read_back_as_written_even_when_cut_off() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.pcapng");
        let mut writer = Writer::create(&path).unwrap();
        let ethernet = writer.interface("Ethernet", true).unwrap();
        let vpn = writer.interface("VPN", false).unwrap();
        let micros = 1_800_000_000_123_456;
        let written = [
            writer
                .packet(ethernet, micros, true, b"first", Some("Process: a"))
                .unwrap(),
            writer
                .packet(vpn, micros + 1, false, b"second!!", None)
                .unwrap(),
        ];
        writer.flush().unwrap();
        assert_eq!(writer.size(), std::fs::metadata(&path).unwrap().len());

        let mut found = Vec::new();
        let names = read(&path, |stored, data, comment| {
            found.push((stored, data.to_vec(), comment.map(str::to_owned)));
        })
        .unwrap();
        assert_eq!(names, ["Ethernet", "VPN"]);
        assert_eq!(
            found[0],
            (
                written[0].clone(),
                b"first".to_vec(),
                Some("Process: a".into())
            )
        );
        assert_eq!(found[1], (written[1].clone(), b"second!!".to_vec(), None));
        assert_eq!(read_bytes(&path, &written[1]).unwrap(), b"second!!");

        let content = std::fs::read(&path).unwrap();
        for end in 0..content.len() {
            std::fs::write(&path, &content[..end]).unwrap();
            let mut count = 0;
            let _ = read(&path, |_, _, _| count += 1);
            assert!(count <= 2);
        }
    }
}
