//! Decodes event data with the layouts from the providers' manifests.
//!
//! A manifest event never changes its layout without a new version, so a layout is chosen
//! by identifier and version. An unknown version is reported instead of guessed.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use crate::{
    providers::{Provider, event},
    reader::{DecodeError, Reader},
};

/// What the event header says.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Header {
    pub(crate) provider: Provider,
    pub(crate) id: u16,
    pub(crate) version: u8,
    /// The process that wrote the event.
    pub(crate) pid: u32,
    pub(crate) filetime: u64,
    /// In bytes.
    pub(crate) pointer_size: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Decoded {
    ProcessStart(ProcessStart),
    ProcessStop {
        pid: u32,
        created: u64,
        exit_code: u32,
        /// File name without folder. Windows cuts it off after 14 characters.
        short_name: String,
    },
    ImageLoad {
        pid: u32,
        image: String,
    },
    DnsCompleted {
        name: String,
        query_type: u32,
        /// Zero, or a Windows error such as 9003 for a name that does not exist.
        status: u32,
        results: String,
    },
    Connection {
        pid: u32,
        accepted: bool,
        local: (IpAddr, u16),
        remote: (IpAddr, u16),
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProcessStart {
    pub(crate) pid: u32,
    pub(crate) created: u64,
    pub(crate) parent_pid: u32,
    pub(crate) session: u32,
    pub(crate) elevated: Option<bool>,
    /// SID of the integrity level.
    pub(crate) label: Option<String>,
    /// An NT path such as `\Device\HarddiskVolume3\Windows\explorer.exe`.
    pub(crate) image: String,
    pub(crate) package: Option<String>,
}

/// Returns `None` for events that RustRaven does not use.
pub(crate) fn decode(header: &Header, data: &[u8]) -> Result<Option<Decoded>, DecodeError> {
    let mut data = Reader(data);
    let version = header.version;
    let decoded = match (header.provider, header.id) {
        (Provider::Process, event::PROCESS_START) => {
            Decoded::ProcessStart(process_start(version, &mut data)?)
        }
        (Provider::Process, event::PROCESS_STOP) => process_stop(version, &mut data)?,
        (Provider::Process, event::IMAGE_LOAD) => {
            image_load(version, header.pointer_size, &mut data)?
        }
        (Provider::Dns, event::DNS_COMPLETED) => dns_completed(version, &mut data)?,
        (Provider::Network, event::CONNECT_V4 | event::CONNECT_V6) => {
            connection(header, false, &mut data)?
        }
        (Provider::Network, event::ACCEPT_V4 | event::ACCEPT_V6) => {
            connection(header, true, &mut data)?
        }
        _ => return Ok(None),
    };
    Ok(Some(decoded))
}

fn process_start(version: u8, data: &mut Reader) -> Result<ProcessStart, DecodeError> {
    if version > 4 {
        return Err(DecodeError::UnknownVersion(version));
    }
    let detailed = version >= 3;
    let pid = data.u32()?;
    if detailed {
        let _sequence = data.u64()?;
    }
    let created = data.u64()?;
    let parent_pid = data.u32()?;
    if detailed {
        let _parent_sequence = data.u64()?;
    }
    let session = data.u32()?;
    if version >= 1 {
        let _flags = data.u32()?;
    }
    let (elevated, label) = if detailed {
        let _elevation_type = data.u32()?;
        (Some(data.u32()? != 0), Some(data.sid()?))
    } else {
        (None, None)
    };
    let image = data.text()?;
    let package = if version >= 2 {
        let _checksum_and_time = data.u64()?;
        Some(data.text()?).filter(|package| !package.is_empty())
    } else {
        None
    };
    Ok(ProcessStart {
        pid,
        created,
        parent_pid,
        session,
        elevated,
        label,
        image,
        package,
    })
}

fn process_stop(version: u8, data: &mut Reader) -> Result<Decoded, DecodeError> {
    if version > 2 {
        return Err(DecodeError::UnknownVersion(version));
    }
    let pid = data.u32()?;
    if version == 2 {
        let _sequence = data.u64()?;
    }
    let created = data.u64()?;
    let _exited = data.u64()?;
    let exit_code = data.u32()?;
    // Elevation type, handles, and committed memory now and at its highest.
    data.take(4 + 4 + 8 + 8)?;
    if version >= 1 {
        // Processor cycles, and five counts of input and output.
        data.take(8 + 5 * 4)?;
    }
    Ok(Decoded::ProcessStop {
        pid,
        created,
        exit_code,
        short_name: data.narrow_text()?,
    })
}

fn image_load(version: u8, pointer: usize, data: &mut Reader) -> Result<Decoded, DecodeError> {
    if version > 0 {
        return Err(DecodeError::UnknownVersion(version));
    }
    let _base_and_size = data.take(2 * pointer)?;
    let pid = data.u32()?;
    let _checksum_time_and_default_base = data.take(4 + 4 + pointer)?;
    Ok(Decoded::ImageLoad {
        pid,
        image: data.text()?,
    })
}

fn dns_completed(version: u8, data: &mut Reader) -> Result<Decoded, DecodeError> {
    if version > 0 {
        return Err(DecodeError::UnknownVersion(version));
    }
    let name = data.text()?;
    let query_type = data.u32()?;
    let _options = data.u64()?;
    let status = data.u32()?;
    Ok(Decoded::DnsCompleted {
        name,
        query_type,
        status,
        results: data.text()?,
    })
}

fn connection(header: &Header, accepted: bool, data: &mut Reader) -> Result<Decoded, DecodeError> {
    if header.version > 0 {
        return Err(DecodeError::UnknownVersion(header.version));
    }
    let pid = data.u32()?;
    let _size = data.u32()?;
    let mut address = || -> Result<IpAddr, DecodeError> {
        Ok(match header.id {
            event::CONNECT_V4 | event::ACCEPT_V4 => Ipv4Addr::from(data.array::<4>()?).into(),
            _ => Ipv6Addr::from(data.array::<16>()?).into(),
        })
    };
    // The manifest calls these "daddr" and "saddr". For accepted connections too, the
    // destination is the other computer.
    let (remote, local) = (address()?, address()?);
    let (remote_port, local_port) = (data.port()?, data.port()?);
    Ok(Decoded::Connection {
        pid,
        accepted,
        local: (local, local_port),
        remote: (remote, remote_port),
    })
}

/// Addresses in the text form that Windows uses, such as
/// `type:  5 www.example.org;::ffff:192.0.2.1;`.
pub(crate) fn dns_addresses(results: &str) -> Vec<IpAddr> {
    results
        .split(';')
        .filter_map(|part| part.trim().parse::<IpAddr>().ok())
        .map(|address| address.to_canonical())
        .collect()
}

#[cfg(test)]
mod tests;
