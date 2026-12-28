//! Names that Windows resolved recently.

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use wmi::WMIConnection;

use crate::PlatformError;

/// An answer in the DNS cache of Windows. It does not say which program asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DnsCacheEntry {
    /// The name that was asked for.
    pub query: String,
    /// The name this record is about, which differs for aliases.
    pub name: String,
    /// Such as `A` or `CNAME`.
    pub record_type: String,
    /// `None` when the name was not found.
    pub data: Option<String>,
    pub seconds_to_live: Option<u32>,
}

/// Documented by Microsoft as the source of PowerShell's `Get-DnsClientCache`.
#[derive(Deserialize)]
#[serde(rename = "MSFT_DNSClientCache", rename_all = "PascalCase")]
struct CacheRecord {
    entry: Option<String>,
    name: Option<String>,
    r#type: Option<u16>,
    data: Option<String>,
    time_to_live: Option<u32>,
}

pub fn dns_cache() -> Result<Vec<DnsCacheEntry>, PlatformError> {
    let failed = |error: wmi::WMIError| PlatformError {
        operation: "Asking Windows for its DNS cache",
        message: error.to_string(),
    };
    let connection = WMIConnection::with_namespace_path(r"ROOT\StandardCimv2").map_err(failed)?;
    let records: Vec<CacheRecord> = connection.query().map_err(failed)?;
    Ok(records.into_iter().filter_map(describe).collect())
}

fn describe(record: CacheRecord) -> Option<DnsCacheEntry> {
    let query = record.entry.or_else(|| record.name.clone())?;
    Some(DnsCacheEntry {
        name: record.name.unwrap_or_else(|| query.clone()),
        query,
        record_type: record
            .r#type
            .map_or_else(|| "unknown".to_owned(), record_type),
        data: record.data.filter(|data| !data.is_empty()),
        seconds_to_live: record.time_to_live,
    })
}

fn record_type(number: u16) -> String {
    match number {
        1 => "A",
        2 => "NS",
        5 => "CNAME",
        6 => "SOA",
        12 => "PTR",
        15 => "MX",
        16 => "TXT",
        28 => "AAAA",
        33 => "SRV",
        65 => "HTTPS",
        other => return format!("TYPE{other}"),
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cache_is_readable_without_elevation() {
        for entry in dns_cache().unwrap() {
            assert!(!entry.query.is_empty() && !entry.record_type.is_empty());
        }
    }

    #[test]
    fn a_name_that_was_not_found_has_no_data() {
        let entry = describe(CacheRecord {
            entry: Some("missing.example".to_owned()),
            name: None,
            r#type: Some(28),
            data: Some(String::new()),
            time_to_live: None,
        })
        .unwrap();
        assert_eq!((entry.record_type.as_str(), entry.data), ("AAAA", None));
        assert_eq!(entry.name, "missing.example");
    }
}
