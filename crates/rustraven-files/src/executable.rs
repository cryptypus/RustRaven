use std::io::{self, Read, Seek, SeekFrom};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The parts of a Windows executable's headers that describe what it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ExecutableInfo {
    pub architecture: String,
    /// What the program needs from Windows, such as a window or a console.
    pub subsystem: Option<String>,
    /// A library (DLL) and not a program.
    pub library: bool,
    pub sections: u16,
}

const DOS_HEADER: usize = 64;
/// Signature, file header, and the optional header up to and including the subsystem.
const PE_HEADERS: usize = 4 + 20 + 70;

/// `None` when the file is not a Windows executable, including when it is cut short.
pub(crate) fn inspect(file: &mut (impl Read + Seek)) -> io::Result<Option<ExecutableInfo>> {
    let dos = read_up_to(file, DOS_HEADER)?;
    let Some(start) = dos
        .get(60..64)
        .filter(|_| dos.starts_with(b"MZ"))
        .and_then(|bytes| Some(u32::from_le_bytes(bytes.try_into().ok()?)))
    else {
        return Ok(None);
    };
    file.seek(SeekFrom::Start(start.into()))?;
    let headers = read_up_to(file, PE_HEADERS)?;
    Ok(parse(&headers))
}

fn read_up_to(file: &mut impl Read, length: usize) -> io::Result<Vec<u8>> {
    let mut buffer = Vec::with_capacity(length);
    file.take(length as u64).read_to_end(&mut buffer)?;
    Ok(buffer)
}

fn parse(headers: &[u8]) -> Option<ExecutableInfo> {
    let number = |at: usize| {
        Some(u16::from_le_bytes(
            headers.get(at..at + 2)?.try_into().ok()?,
        ))
    };
    if !headers.starts_with(b"PE\0\0") {
        return None;
    }
    let architecture = match number(4)? {
        0x8664 => "x64".to_owned(),
        0x014C => "x86".to_owned(),
        0xAA64 => "ARM64".to_owned(),
        0x01C4 => "ARM".to_owned(),
        other => format!("unrecognised (0x{other:04X})"),
    };
    let optional_header_size = number(20)?;
    let subsystem = number(24 + 68).filter(|_| optional_header_size >= 70);
    Some(ExecutableInfo {
        architecture,
        subsystem: subsystem.map(|subsystem| match subsystem {
            1 => "Driver or system program".to_owned(),
            2 => "Windows program".to_owned(),
            3 => "Console program".to_owned(),
            10..=13 => "Firmware program".to_owned(),
            other => format!("unrecognised ({other})"),
        }),
        library: number(22)? & 0x2000 != 0,
        sections: number(6)?,
    })
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn sample() -> Vec<u8> {
        let mut file = vec![0; 200];
        file[..2].copy_from_slice(b"MZ");
        file[60] = 80;
        let pe = &mut file[80..];
        pe[..4].copy_from_slice(b"PE\0\0");
        pe[4..6].copy_from_slice(&0xAA64u16.to_le_bytes());
        pe[6] = 5;
        pe[20] = 240;
        pe[22..24].copy_from_slice(&0x2022u16.to_le_bytes());
        pe[24 + 68] = 3;
        file
    }

    #[test]
    fn headers_are_read() {
        let info = inspect(&mut Cursor::new(sample())).unwrap().unwrap();
        assert_eq!(info.architecture, "ARM64");
        assert_eq!(info.subsystem.as_deref(), Some("Console program"));
        assert!(info.library);
        assert_eq!(info.sections, 5);
    }

    #[test]
    fn damaged_files_never_panic() {
        let sample = sample();
        for length in 0..sample.len() {
            inspect(&mut Cursor::new(&sample[..length])).unwrap();
        }
        let mut far = sample;
        far[60..64].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(inspect(&mut Cursor::new(far)).unwrap(), None);
    }
}
