//! Export as HAR 1.2, which browsers and other tools can open.

use base64::{Engine, engine::general_purpose::STANDARD};
use rustraven_core::Timestamp;
use serde_json::{Value, json};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use super::{Exchange, ExchangeState, Message, body::unpack};

fn date(time: Timestamp) -> String {
    let nanos = i128::from(time.as_micros()) * 1_000;
    OffsetDateTime::from_unix_timestamp_nanos(nanos)
        .ok()
        .and_then(|t| t.format(&Rfc3339).ok())
        .unwrap_or_default()
}

fn headers(message: &Message) -> Value {
    let headers = message.headers.iter();
    headers
        .map(|h| json!({ "name": h.name, "value": h.value }))
        .collect()
}

/// `-1` stands for "does not apply".
fn milliseconds(micros: Option<u64>) -> Value {
    micros.map_or(json!(-1), |us| json!(us as f64 / 1_000.0))
}

/// `query` as pairs, still percent-encoded like the address.
fn query(url: &str) -> Value {
    let query = url.split_once('?').map_or("", |(_, query)| query);
    let pairs = query.split('&').filter(|pair| !pair.is_empty());
    pairs
        .map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            json!({ "name": name, "value": value })
        })
        .collect()
}

fn text(message: &Message, data: &[u8]) -> (String, bool) {
    let encoding = message.header("content-encoding").unwrap_or_default();
    let data = unpack(data, encoding).map_or_else(|_| data.to_vec(), |(data, _)| data);
    match String::from_utf8(data) {
        Ok(text) => (text, false),
        Err(error) => (STANDARD.encode(error.as_bytes()), true),
    }
}

pub(crate) fn entry(exchange: &Exchange, request_body: &[u8], response_body: &[u8]) -> Value {
    let kind = |m: &Message| m.header("content-type").unwrap_or_default().to_owned();
    let request = &exchange.request;
    let mut entry = json!({
        "startedDateTime": date(exchange.started_at),
        "time": exchange.timing.total.unwrap_or_default() as f64 / 1_000.0,
        "request": {
            "method": exchange.method,
            "url": exchange.url,
            "httpVersion": "HTTP/1.1",
            "cookies": [],
            "headers": headers(request),
            "queryString": query(&exchange.url),
            "headersSize": -1,
            "bodySize": request.body_bytes,
        },
        "cache": {},
        "timings": {
            "blocked": -1,
            "dns": -1,
            // The format counts TLS as part of connecting.
            "connect": milliseconds(
                exchange.timing.connect.map(|c| c + exchange.timing.tls.unwrap_or_default())
            ),
            "ssl": milliseconds(exchange.timing.tls),
            "send": 0,
            "wait": exchange.timing.wait.unwrap_or_default() as f64 / 1_000.0,
            "receive": exchange.timing.receive.unwrap_or_default() as f64 / 1_000.0,
        },
    });
    if request.body_bytes > 0 {
        let (text, _) = text(request, request_body);
        entry["request"]["postData"] = json!({ "mimeType": kind(request), "text": text });
    }
    let empty = Message::default();
    let response = exchange.response.as_ref().unwrap_or(&empty);
    let (text, encoded) = text(response, response_body);
    let mut content = json!({
        "size": response.body_bytes,
        "mimeType": kind(response),
        "text": text,
    });
    if encoded {
        content["encoding"] = json!("base64");
    }
    entry["response"] = json!({
        "status": exchange.status.unwrap_or_default(),
        "statusText": "",
        "httpVersion": "HTTP/1.1",
        "cookies": [],
        "headers": headers(response),
        "content": content,
        "redirectURL": response.header("location").unwrap_or_default(),
        "headersSize": -1,
        "bodySize": response.body_bytes,
    });
    let mut notes = exchange.changes.clone();
    notes.extend(exchange.effects.iter().map(|effect| {
        let who = effect.rule.as_deref().unwrap_or("The user");
        format!("{who}: {}", effect.text)
    }));
    if let ExchangeState::Failed { reason } = &exchange.state {
        notes.push(reason.clone());
    }
    if exchange.tunnel {
        notes.push("Encrypted connection that was not read".to_owned());
    }
    if request.body_cut || response.body_cut {
        notes.push("A body is not complete".to_owned());
    }
    notes.extend(exchange.process.as_ref().map(|p| format!("Sent by {p}")));
    if !notes.is_empty() {
        entry["comment"] = json!(notes.join(". "));
    }
    entry
}

pub(crate) fn document(entries: Vec<Value>) -> Value {
    json!({
        "log": {
            "version": "1.2",
            "creator": { "name": "RustRaven", "version": env!("CARGO_PKG_VERSION") },
            "entries": entries,
        }
    })
}
