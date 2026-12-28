use std::fmt::Write;

use rustraven_core::{Provenance, Timestamp};
use serde_json::Value;

use crate::Report;

const STYLE: &str = "body{font:14px/1.5 'Segoe UI',sans-serif;color:#1a1f24;max-width:60rem;\
margin:2.5rem auto;padding:0 1.5rem}h1{font-size:1.5rem;margin:0}h2{font-size:1.05rem;\
margin:2.2rem 0 .5rem}h3{font-size:1rem;margin:1.4rem 0 .2rem}table{border-collapse:collapse;\
width:100%}td,th{text-align:left;vertical-align:top;padding:.2rem 1rem .2rem 0;\
overflow-wrap:anywhere}th{font-weight:400;color:#56606a;white-space:nowrap;width:1%}\
.m{color:#56606a}.w{color:#a03000}code{font-family:Consolas,monospace;font-size:.92em}\
@media print{body{margin:0;max-width:none}h3,tr{break-inside:avoid}}";

fn escape(text: &str) -> String {
    let mut safe = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => safe.push_str("&amp;"),
            '<' => safe.push_str("&lt;"),
            '>' => safe.push_str("&gt;"),
            '"' => safe.push_str("&quot;"),
            '\'' => safe.push_str("&#39;"),
            // Other control characters have no meaning in a report and can hide text.
            c if c.is_control() && c != '\n' && c != '\t' => safe.push('\u{fffd}'),
            c => safe.push(c),
        }
    }
    safe
}

/// UTC, as `2026-01-31 12:00:00`.
fn time(at: Timestamp) -> String {
    let seconds = at.as_micros().div_euclid(1_000_000);
    let (days, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    // The usual conversion from days to a civil date, with years starting in March.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let day = doy - (153 * mp + 2) / 5 + 1;
    let (h, m, s) = (rest / 3_600, rest / 60 % 60, rest % 60);
    format!("{year:04}-{month:02}-{day:02} {h:02}:{m:02}:{s:02}")
}

/// A single file without scripts or anything loaded from elsewhere.
pub fn render(report: &Report) -> String {
    let mut page = String::new();
    // Writing to a String cannot fail.
    let _ = write(&mut page, report);
    page
}

fn write(page: &mut String, report: &Report) -> std::fmt::Result {
    let name = escape(&report.name);
    write!(
        page,
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; \
         style-src 'unsafe-inline'\"><title>{name}</title><style>{STYLE}</style></head><body>\
         <h1>{name}</h1><p class=\"m\">Investigation report. All times are UTC.</p>"
    )?;
    if !report.description.is_empty() {
        write!(page, "<p>{}</p>", lines(&report.description))?;
    }
    page.push_str("<table>");
    for (label, value) in [
        ("Computer", report.computer.clone()),
        ("Status", report.status.clone()),
        ("Started", time(report.created_at)),
        ("Exported", time(report.exported_at)),
        ("RustRaven", report.tool_version.clone()),
    ] {
        row(page, label, &escape(&value))?;
    }
    page.push_str("</table><h2>Missing data and limits</h2><ul>");
    for limit in &report.limitations {
        write!(page, "<li>{}</li>", escape(limit))?;
    }
    page.push_str("</ul>");

    if !report.notes.is_empty() {
        page.push_str("<h2>Notes</h2>");
        for (at, text) in &report.notes {
            write!(
                page,
                "<p><span class=\"m\">{}</span><br>{}</p>",
                time(*at),
                lines(text)
            )?;
        }
    }

    write!(page, "<h2>Evidence ({})</h2>", report.evidence.len())?;
    for item in &report.evidence {
        write!(page, "<h3>{}</h3><table>", escape(&item.title))?;
        row(page, "Kind", &escape(&item.kind))?;
        row(page, "Source", &escape(&item.source))?;
        if let Some(at) = item.occurred_at {
            row(page, "Occurred", &time(at))?;
        }
        row(page, "Collected", &time(item.collected_at))?;
        let intact = match item.intact {
            true => "",
            false => " <span class=\"w\">does not match the content</span>",
        };
        row(
            page,
            "SHA-256",
            &format!("<code>{}</code>{intact}", escape(&item.sha256)),
        )?;
        content(page, &item.content)?;
        page.push_str("</table>");
    }

    if !report.relations.is_empty() {
        page.push_str("<h2>Relationships</h2><table>");
        for relation in &report.relations {
            let basis = match &relation.provenance {
                Provenance::Observed { event_id } => format!("observed in event {event_id}"),
                Provenance::Inferred { reason } => format!("inferred: {}", escape(reason)),
            };
            let kind = format!("{:?}", relation.kind);
            write!(
                page,
                "<tr><td>{}</td><td class=\"m\">{}</td><td>{}</td><td class=\"m\">{basis}</td></tr>",
                escape(&relation.from.label),
                escape(&words(&kind)),
                escape(&relation.to.label),
            )?;
        }
        page.push_str("</table>");
    }
    page.push_str("</body></html>\n");
    Ok(())
}

/// `RunsFrom` becomes `runs from`.
fn words(name: &str) -> String {
    let mut text = String::new();
    for c in name.chars() {
        if c.is_uppercase() && !text.is_empty() {
            text.push(' ');
        }
        text.extend(c.to_lowercase());
    }
    text
}

fn lines(text: &str) -> String {
    escape(text).replace('\n', "<br>")
}

fn row(page: &mut String, label: &str, html: &str) -> std::fmt::Result {
    write!(page, "<tr><th>{}</th><td>{html}</td></tr>", escape(label))
}

/// Values of an object as rows. Nested values are shown as JSON.
fn content(page: &mut String, value: &Value) -> std::fmt::Result {
    let Some(object) = value.as_object() else {
        return row(page, "Content", &escape(&value.to_string()));
    };
    for (name, value) in object {
        match value {
            Value::Null => {}
            Value::String(text) => row(page, name, &lines(text))?,
            Value::Object(inner) if name == "normalized" => {
                for (name, value) in inner {
                    let text = value
                        .as_str()
                        .map_or_else(|| value.to_string(), str::to_owned);
                    row(page, name, &lines(&text))?;
                }
            }
            other => row(
                page,
                name,
                &format!("<code>{}</code>", escape(&other.to_string())),
            )?,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ReportEvidence;

    #[test]
    fn hostile_text_stays_text() {
        let hostile = "<script>alert(1)</script>\"'&\u{202e}\u{1b}";
        let at = Timestamp::from_micros(1_709_208_000_000_000);
        let page = render(&Report {
            name: hostile.into(),
            description: hostile.into(),
            status: "open".into(),
            computer: hostile.into(),
            created_at: at,
            exported_at: at,
            tool_version: "0".into(),
            notes: vec![(at, hostile.into())],
            evidence: vec![ReportEvidence {
                kind: "event".into(),
                title: hostile.into(),
                source: hostile.into(),
                severity: None,
                occurred_at: Some(at),
                collected_at: at,
                sha256: "00".into(),
                intact: false,
                content: serde_json::json!({hostile: hostile, "list": [hostile]}),
            }],
            relations: Vec::new(),
            limitations: vec![hostile.into()],
        });
        assert!(!page.contains("<script"));
        assert!(page.contains("2024-02-29 12:00:00"));
        assert!(page.contains("does not match the content"));
        assert_eq!(
            page.matches("<table>").count(),
            page.matches("</table>").count()
        );
    }
}
