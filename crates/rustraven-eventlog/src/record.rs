//! Parses the XML form of a log record.

use roxmltree::{Document, Node};
use rustraven_core::Timestamp;

/// A log record as Windows describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Record {
    pub(crate) provider: String,
    pub(crate) event_id: u32,
    pub(crate) level: u8,
    pub(crate) record_id: u64,
    pub(crate) channel: String,
    pub(crate) computer: String,
    pub(crate) time: Timestamp,
    /// The time as written in the record, which is finer than `time`.
    pub(crate) time_text: String,
    /// The process that wrote the record.
    pub(crate) pid: Option<u32>,
    pub(crate) user_sid: Option<String>,
    /// The record's own fields, in order. Unnamed ones are called `param1`, `param2`, as
    /// in Windows' own older records.
    pub(crate) data: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum RecordError {
    #[error("the record is not valid XML: {0}")]
    Xml(String),
    #[error("the record has no valid {0}")]
    Missing(&'static str),
}

impl Record {
    pub(crate) fn parse(xml: &str) -> Result<Self, RecordError> {
        match Document::parse(xml) {
            Ok(document) => Self::read(&document),
            Err(error) => {
                // Programs can write characters into their fields that XML does not allow.
                // The part that Windows itself writes is still readable, and enough to
                // store the record.
                const END: &str = "</System>";
                let end = xml
                    .find(END)
                    .ok_or_else(|| RecordError::Xml(error.to_string()))?;
                let system = format!("{}</Event>", &xml[..end + END.len()]);
                let document =
                    Document::parse(&system).map_err(|_| RecordError::Xml(error.to_string()))?;
                Self::read(&document)
            }
        }
    }

    fn read(document: &Document) -> Result<Self, RecordError> {
        let event = document.root_element();
        let system = child(event, "System").ok_or(RecordError::Missing("System element"))?;
        let attribute = |element, name| child(system, element)?.attribute(name);
        let text = |name| child(system, name).and_then(|node| node.text());
        let number = |name| text(name)?.trim().parse::<u64>().ok();

        let time_text = attribute("TimeCreated", "SystemTime").unwrap_or_default();
        Ok(Self {
            provider: attribute("Provider", "Name")
                .or_else(|| attribute("Provider", "EventSourceName"))
                .ok_or(RecordError::Missing("provider"))?
                .to_owned(),
            event_id: number("EventID")
                .and_then(|id| id.try_into().ok())
                .ok_or(RecordError::Missing("event ID"))?,
            level: number("Level").and_then(|l| l.try_into().ok()).unwrap_or(0),
            record_id: number("EventRecordID").ok_or(RecordError::Missing("record ID"))?,
            channel: text("Channel").unwrap_or_default().to_owned(),
            computer: text("Computer").unwrap_or_default().to_owned(),
            time: parse_time(time_text).ok_or(RecordError::Missing("time"))?,
            time_text: time_text.to_owned(),
            pid: attribute("Execution", "ProcessID")
                .and_then(|pid| pid.parse().ok())
                .filter(|pid| *pid != 0),
            user_sid: attribute("Security", "UserID").map(str::to_owned),
            data: data(event),
        })
    }

    /// The value of one of the record's own fields. Windows writes "-" for an empty one.
    pub(crate) fn get(&self, name: &str) -> Option<&str> {
        self.data
            .iter()
            .find(|(field, _)| field == name)
            .map(|(_, value)| value.trim())
            .filter(|value| !value.is_empty() && *value != "-")
    }
}

fn child<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    node.children().find(|c| c.tag_name().name() == name)
}

fn data(event: Node) -> Vec<(String, String)> {
    let mut fields: Vec<(String, String)> = Vec::new();
    let mut add = |name: &str, value: Option<&str>| {
        let taken = |name: &str| fields.iter().any(|(field, _)| field == name);
        let mut unique = name.to_owned();
        let mut count = 2;
        while taken(&unique) {
            unique = format!("{name}.{count}");
            count += 1;
        }
        fields.push((unique, value.unwrap_or_default().to_owned()));
    };
    if let Some(data) = child(event, "EventData") {
        let elements = data.children().filter(Node::is_element);
        for (index, element) in elements.enumerate() {
            match element.attribute("Name") {
                Some(name) => add(name, element.text()),
                None if element.tag_name().name() == "Data" => {
                    add(&format!("param{}", index + 1), element.text());
                }
                // Such as `Binary`.
                None => add(element.tag_name().name(), element.text()),
            }
        }
    }
    // Some providers describe their data with elements of their own.
    if let Some(data) = child(event, "UserData") {
        let leaf = |node: &Node| node.is_element() && !node.children().any(|c| c.is_element());
        for element in data.descendants().skip(1).filter(leaf) {
            add(element.tag_name().name(), element.text());
        }
    }
    fields
}

/// Reads times such as `2026-12-28T16:41:05.1234567Z`.
fn parse_time(text: &str) -> Option<Timestamp> {
    let (date, time) = text.strip_suffix('Z')?.split_once('T')?;
    let digits = |part: &str| -> Option<i64> {
        let valid = !part.is_empty() && part.len() <= 9 && part.bytes().all(|b| b.is_ascii_digit());
        if valid { part.parse().ok() } else { None }
    };
    let mut date = date.split('-').map(digits);
    let (year, month, day) = (date.next()??, date.next()??, date.next()??);
    let (clock, fraction) = time.split_once('.').unwrap_or((time, "0"));
    let mut clock = clock.split(':').map(digits);
    let (hour, minute, second) = (clock.next()??, clock.next()??, clock.next()??);
    let valid = (1601..=9999).contains(&year)
        && (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && hour < 24
        && minute < 60
        && second < 61;
    if !valid || date.next().is_some() || clock.next().is_some() {
        return None;
    }
    let micros = digits(fraction)? * 1_000_000 / 10i64.pow(fraction.len() as u32);
    let seconds = days_since_1970(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second;
    Some(Timestamp::from_micros(seconds * 1_000_000 + micros))
}

/// Counts days in years that start in March, so that a leap day comes last.
fn days_since_1970(year: i64, month: i64, day: i64) -> i64 {
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let before_month = (153 * month + 2) / 5;
    year * 365 + year / 4 - year / 100 + year / 400 + before_month + day - 1 - 719_468
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn xml(provider: &str, id: u32, data: &str) -> String {
        format!(
            "<Event xmlns='http://schemas.microsoft.com/win/2004/08/events/event'><System>\
             <Provider Name='{provider}' Guid='{{00000000-0000-0000-0000-000000000000}}'/>\
             <EventID Qualifiers='16384'>{id}</EventID><Version>0</Version><Level>2</Level>\
             <Task>0</Task><Opcode>0</Opcode><Keywords>0x80000000000000</Keywords>\
             <TimeCreated SystemTime='2026-12-28T16:41:05.1234567Z'/>\
             <EventRecordID>76399</EventRecordID><Correlation/>\
             <Execution ProcessID='1220' ThreadID='8'/><Channel>System</Channel>\
             <Computer>pc</Computer><Security UserID='S-1-5-18'/></System>{data}</Event>"
        )
    }

    #[test]
    fn a_record_is_read_completely() {
        let data = "<EventData><Data Name='A'>1 &lt; 2</Data><Data>second</Data>\
                    <Data Name='A'>again</Data><Data Name='Empty'/><Binary>00FF</Binary></EventData>";
        let record = Record::parse(&xml("Test", 7, data)).unwrap();
        assert_eq!((record.provider.as_str(), record.event_id), ("Test", 7));
        assert_eq!((record.level, record.record_id), (2, 76_399));
        assert_eq!(
            (record.channel.as_str(), record.pid),
            ("System", Some(1220))
        );
        assert_eq!(record.user_sid.as_deref(), Some("S-1-5-18"));
        assert_eq!(record.time.as_micros(), 1_798_476_065_123_456);
        let fields: Vec<_> = record
            .data
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        assert_eq!(
            fields,
            [
                ("A", "1 < 2"),
                ("param2", "second"),
                ("A.2", "again"),
                ("Empty", ""),
                ("Binary", "00FF"),
            ]
        );
        assert_eq!(record.get("Empty"), None);
    }

    #[test]
    fn user_data_is_read_from_its_innermost_elements() {
        let data = "<UserData><LogFileCleared xmlns='x'><SubjectUserName>a</SubjectUserName>\
                    <Channel>System</Channel></LogFileCleared></UserData>";
        let record = Record::parse(&xml("Microsoft-Windows-Eventlog", 104, data)).unwrap();
        assert_eq!(record.get("SubjectUserName"), Some("a"));
        assert_eq!(record.data.len(), 2);
    }

    #[test]
    fn no_truncated_or_damaged_record_panics() {
        let whole = xml(
            "Test",
            7,
            "<EventData><Data Name='ü'>€ &amp;</Data></EventData>",
        );
        assert!(whole.contains('€'));
        for end in (0..whole.len()).filter(|end| whole.is_char_boundary(*end)) {
            let _ = Record::parse(&whole[..end]);
        }
        for (index, _) in whole.char_indices() {
            let mut damaged = whole.clone();
            damaged.replace_range(
                index..index + whole[index..].chars().next().unwrap().len_utf8(),
                "<",
            );
            let _ = Record::parse(&damaged);
        }
        assert!(Record::parse("").is_err());
        assert!(Record::parse(&"<a>".repeat(100_000)).is_err());
    }

    #[test]
    fn a_record_with_forbidden_characters_is_kept_without_its_fields() {
        let data = "<EventData><Data Name='A'>\u{1}</Data></EventData>";
        let record = Record::parse(&xml("Test", 7, data)).unwrap();
        assert_eq!((record.record_id, record.data.len()), (76_399, 0));
    }

    #[test]
    fn times_are_converted_exactly() {
        let micros = |text| parse_time(text).map(Timestamp::as_micros);
        assert_eq!(micros("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(micros("2000-03-01T00:00:00.5Z"), Some(951_868_800_500_000));
        assert_eq!(
            micros("2024-02-29T23:59:59.999999999Z"),
            Some(1_709_251_199_999_999)
        );
        assert_eq!(
            micros("1601-01-01T00:00:00.000Z"),
            Some(-11_644_473_600_000_000)
        );
        for wrong in [
            "",
            "Z",
            "2024-02-29",
            "2024-13-01T00:00:00Z",
            "2024-01-01T25:00:00Z",
            "2024-01-01T00:00:00.Z",
            "2024-01-01T00:00:00.0000000000Z",
            "-024-01-01T00:00:00Z",
        ] {
            assert_eq!(micros(wrong), None, "{wrong}");
        }
    }
}
