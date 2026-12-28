//! Rules that mark, hide, hold or change what passes the proxy.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{Exchange, Header, Highlight, Message};
use crate::filter::glob;

const MAX_RULES: usize = 200;
const MAX_PARTS: usize = 50;
const MAX_TEXT: usize = 1024 * 1024;
const MAX_DELAY: u32 = 60_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct HttpRule {
    pub name: String,
    pub enabled: bool,
    pub matching: MatchMode,
    /// A rule without conditions applies to everything.
    pub conditions: Vec<HttpCondition>,
    pub actions: Vec<HttpAction>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum MatchMode {
    All,
    Any,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct HttpCondition {
    pub field: HttpField,
    /// Name of the header or query parameter, for fields that need one.
    pub name: String,
    pub negated: bool,
    pub operator: HttpOperator,
    pub value: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum HttpField {
    Method,
    Url,
    Host,
    Path,
    QueryParameter,
    Process,
    RequestHeader,
    RequestBody,
    Status,
    ResponseHeader,
    ResponseBody,
    ResponseSize,
    /// Milliseconds until the answer began.
    WaitTime,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum HttpOperator {
    Equals,
    Contains,
    StartsWith,
    EndsWith,
    /// With `*` for any text.
    Matches,
    Greater,
    Less,
    Exists,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum MessageKind {
    Request,
    Response,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
#[ts(export)]
pub enum HttpAction {
    Highlight {
        color: Highlight,
    },
    Hide,
    /// Holds the message until the user lets it go on.
    Break {
        message: MessageKind,
    },
    /// Answers with status 403 without contacting the server.
    Block,
    /// Answers without contacting the server.
    Respond {
        status: u16,
        content_type: String,
        body: String,
    },
    Delay {
        milliseconds: u32,
    },
    ReplaceUrl {
        find: String,
        replace: String,
    },
    SetHeader {
        message: MessageKind,
        name: String,
        value: String,
    },
    RemoveHeader {
        message: MessageKind,
        name: String,
    },
    ReplaceBody {
        message: MessageKind,
        find: String,
        replace: String,
    },
    SetStatus {
        status: u16,
    },
}

impl HttpField {
    fn of_response(self) -> bool {
        matches!(
            self,
            Self::Status
                | Self::ResponseHeader
                | Self::ResponseBody
                | Self::ResponseSize
                | Self::WaitTime
        )
    }

    fn needs_name(self) -> bool {
        matches!(
            self,
            Self::QueryParameter | Self::RequestHeader | Self::ResponseHeader
        )
    }
}

impl HttpAction {
    /// Which message it works on. `None` for what works at any time.
    fn message(&self) -> Option<MessageKind> {
        match self {
            Self::Highlight { .. } | Self::Hide => None,
            Self::Break { message }
            | Self::SetHeader { message, .. }
            | Self::RemoveHeader { message, .. }
            | Self::ReplaceBody { message, .. } => Some(*message),
            Self::SetStatus { .. } => Some(MessageKind::Response),
            Self::Block | Self::Respond { .. } | Self::Delay { .. } | Self::ReplaceUrl { .. } => {
                Some(MessageKind::Request)
            }
        }
    }

    /// Whether the whole body has to be there first.
    fn needs_body(&self) -> bool {
        matches!(self, Self::Break { .. } | Self::ReplaceBody { .. })
    }
}

pub(crate) fn is_header_name(name: &str) -> bool {
    hyper::header::HeaderName::from_bytes(name.as_bytes()).is_ok()
}

/// Set by the proxy itself, because a wrong value would break the connection.
pub(crate) fn is_managed_header(name: &str) -> bool {
    [
        "connection",
        "content-length",
        "keep-alive",
        "proxy-authenticate",
        "proxy-authorization",
        "proxy-connection",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
    ]
    .iter()
    .any(|managed| name.eq_ignore_ascii_case(managed))
}

/// Explains the first mistake, naming the rule.
pub(crate) fn check(rules: &[HttpRule]) -> Result<(), String> {
    if rules.len() > MAX_RULES {
        return Err(format!("There can be at most {MAX_RULES} rules"));
    }
    for rule in rules {
        check_rule(rule).map_err(|problem| format!("{}: {problem}", rule.name))?;
    }
    Ok(())
}

fn check_rule(rule: &HttpRule) -> Result<(), String> {
    if rule.name.trim().is_empty() {
        return Err("Give the rule a name".into());
    }
    if rule.actions.is_empty() {
        return Err("Choose what the rule does".into());
    }
    if rule.conditions.len() > MAX_PARTS || rule.actions.len() > MAX_PARTS {
        return Err(format!("Use at most {MAX_PARTS} conditions and actions"));
    }
    for condition in &rule.conditions {
        if condition.field.needs_name() && condition.name.trim().is_empty() {
            return Err("A header or parameter needs its name".into());
        }
        let number = condition.value.trim().parse::<f64>().is_ok();
        match condition.operator {
            HttpOperator::Greater | HttpOperator::Less if !number => {
                return Err(format!("“{}” is not a number", condition.value));
            }
            HttpOperator::Exists => {}
            _ if condition.value.is_empty() => return Err("A condition needs a value".into()),
            _ => {}
        }
        if condition.value.len() > MAX_TEXT {
            return Err("A value is too long".into());
        }
    }
    let after_response = rule.conditions.iter().any(|c| c.field.of_response());
    for action in &rule.actions {
        if after_response && action.message() == Some(MessageKind::Request) {
            return Err(
                "The request was already sent when the response is known, so it cannot be \
                 changed or held any more"
                    .into(),
            );
        }
        match action {
            HttpAction::SetHeader { name, value, .. } => {
                check_header(name)?;
                if hyper::header::HeaderValue::from_str(value).is_err() {
                    return Err(format!(
                        "The value of {name} has characters that are not allowed"
                    ));
                }
            }
            HttpAction::RemoveHeader { name, .. } => check_header(name)?,
            HttpAction::ReplaceBody { find, replace, .. }
            | HttpAction::ReplaceUrl { find, replace } => {
                if find.is_empty() {
                    return Err("Say which text to replace".into());
                }
                if find.len() + replace.len() > MAX_TEXT {
                    return Err("The text to replace is too long".into());
                }
            }
            HttpAction::Respond {
                status,
                content_type,
                body,
            } => {
                check_status(*status)?;
                if hyper::header::HeaderValue::from_str(content_type).is_err() {
                    return Err("The content type has characters that are not allowed".into());
                }
                if body.len() > MAX_TEXT {
                    return Err("The answer is too long".into());
                }
            }
            HttpAction::SetStatus { status } => check_status(*status)?,
            HttpAction::Delay { milliseconds } if *milliseconds > MAX_DELAY => {
                return Err("A delay can take at most 60 seconds".into());
            }
            _ => {}
        }
    }
    Ok(())
}

fn check_header(name: &str) -> Result<(), String> {
    if !is_header_name(name) {
        return Err(format!("“{name}” is not a header name"));
    }
    if is_managed_header(name) {
        return Err(format!("{name} is set by the proxy itself"));
    }
    Ok(())
}

fn check_status(status: u16) -> Result<(), String> {
    if (200..=599).contains(&status) {
        Ok(())
    } else {
        Err(format!("{status} is not a status from 200 to 599"))
    }
}

/// What conditions can look at. Bodies are `None` until they are there.
pub(crate) struct Facts<'a> {
    pub exchange: &'a Exchange,
    pub request_body: Option<&'a str>,
    pub response_body: Option<&'a str>,
}

impl HttpCondition {
    /// `None` when it depends on a body that is not there.
    fn holds(&self, facts: &Facts) -> Option<bool> {
        let exchange = facts.exchange;
        let header = |message: Option<&Message>| -> Vec<String> {
            message
                .into_iter()
                .flat_map(|m| &m.headers)
                .filter(|h| h.name.eq_ignore_ascii_case(self.name.trim()))
                .map(|h| h.value.clone())
                .collect()
        };
        let response = exchange.response.as_ref();
        let values: Vec<String> = match self.field {
            HttpField::Method => vec![exchange.method.clone()],
            HttpField::Url => vec![exchange.url.clone()],
            HttpField::Host => vec![exchange.host.clone()],
            HttpField::Path => {
                let path = exchange.path.split('?').next().unwrap_or_default();
                vec![path.to_owned()]
            }
            HttpField::QueryParameter => query(&exchange.path)
                .into_iter()
                .filter(|(name, _)| name == self.name.trim())
                .map(|(_, value)| value)
                .collect(),
            HttpField::Process => exchange.process.iter().cloned().collect(),
            HttpField::RequestHeader => header(Some(&exchange.request)),
            HttpField::RequestBody => vec![facts.request_body?.to_owned()],
            HttpField::Status => exchange.status.iter().map(u16::to_string).collect(),
            HttpField::ResponseHeader => header(response),
            HttpField::ResponseBody => vec![facts.response_body?.to_owned()],
            HttpField::ResponseSize => response
                .and_then(|r| r.header("content-length").map(str::to_owned))
                .into_iter()
                .collect(),
            HttpField::WaitTime => exchange
                .timing
                .wait
                .map(|us| (us / 1_000).to_string())
                .into_iter()
                .collect(),
        };
        let wanted = self.value.to_lowercase();
        let number = wanted.trim().parse::<f64>().ok();
        let found = values.iter().any(|value| {
            let value = value.to_lowercase();
            let compare = |test: fn(&f64, &f64) -> bool| {
                let actual = value.trim().parse::<f64>().ok();
                actual.zip(number).is_some_and(|(a, b)| test(&a, &b))
            };
            match self.operator {
                HttpOperator::Equals => value == wanted,
                HttpOperator::Contains => value.contains(&wanted),
                HttpOperator::StartsWith => value.starts_with(&wanted),
                HttpOperator::EndsWith => value.ends_with(&wanted),
                HttpOperator::Matches => glob(&wanted, &value),
                HttpOperator::Greater => compare(f64::gt),
                HttpOperator::Less => compare(f64::lt),
                HttpOperator::Exists => true,
            }
        });
        Some(found != self.negated)
    }
}

/// The parameters of an address, decoded.
pub(crate) fn query(path: &str) -> Vec<(String, String)> {
    let query = path.split_once('?').map_or("", |(_, query)| query);
    let pairs = query.split('&').filter(|pair| !pair.is_empty());
    pairs
        .map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            (decode(name), decode(value))
        })
        .collect()
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(byte) = bytes.get(at) {
        let code = bytes
            .get(at + 1..at + 3)
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match (byte, code) {
            (b'%', Some(code)) => {
                output.push(code);
                at += 2;
            }
            (b'+', _) => output.push(b' '),
            (other, _) => output.push(*other),
        }
        at += 1;
    }
    String::from_utf8_lossy(&output).into_owned()
}

impl HttpRule {
    fn is_for(&self, stage: MessageKind) -> bool {
        self.enabled
            && (stage == MessageKind::Response
                || !self.conditions.iter().any(|c| c.field.of_response()))
    }

    /// `None` when it cannot be said without a body.
    fn holds(&self, facts: &Facts) -> Option<bool> {
        let mut unknown = false;
        for condition in &self.conditions {
            match (condition.holds(facts), self.matching) {
                (Some(true), MatchMode::Any) => return Some(true),
                (Some(false), MatchMode::All) => return Some(false),
                (None, _) => unknown = true,
                _ => {}
            }
        }
        if unknown {
            return None;
        }
        Some(self.conditions.is_empty() || self.matching == MatchMode::All)
    }

    fn actions_at(&self, stage: MessageKind) -> impl Iterator<Item = &HttpAction> {
        // Marks belong to the earliest moment at which the rule can be decided.
        let after_response = self.conditions.iter().any(|c| c.field.of_response());
        let earliest = if after_response {
            MessageKind::Response
        } else {
            MessageKind::Request
        };
        self.actions
            .iter()
            .filter(move |action| action.message().unwrap_or(earliest) == stage)
    }
}

/// Whether a rule needs the body of this message, so that it cannot just flow through.
pub(crate) fn needs_body(rules: &[HttpRule], stage: MessageKind, facts: &Facts) -> bool {
    rules.iter().filter(|rule| rule.is_for(stage)).any(|rule| {
        let mut actions = rule.actions_at(stage).peekable();
        match rule.holds(facts) {
            Some(true) => actions.any(HttpAction::needs_body),
            Some(false) => false,
            None => actions.peek().is_some(),
        }
    })
}

/// Whether a rule applies to a finished exchange. `None` if that depends on a body.
pub(crate) fn fits(rule: &HttpRule, exchange: &Exchange) -> Option<bool> {
    rule.holds(&Facts {
        exchange,
        request_body: None,
        response_body: None,
    })
}

/// The actions to take now, in order, with the names of their rules.
pub(crate) fn decide<'a>(
    rules: &'a [HttpRule],
    stage: MessageKind,
    facts: &Facts,
) -> Vec<(&'a str, &'a HttpAction)> {
    rules
        .iter()
        .filter(|rule| rule.is_for(stage) && rule.holds(facts) == Some(true))
        .flat_map(|rule| rule.actions_at(stage).map(|a| (rule.name.as_str(), a)))
        .collect()
}

/// Replaces every header of that name, keeping its place.
pub(crate) fn set_header(headers: &mut Vec<Header>, name: &str, value: &str) {
    let mut placed = false;
    headers.retain_mut(|header| {
        if !header.name.eq_ignore_ascii_case(name) {
            return true;
        }
        value.clone_into(&mut header.value);
        !std::mem::replace(&mut placed, true)
    });
    if !placed {
        headers.push(Header {
            name: name.to_owned(),
            value: value.to_owned(),
        });
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{super::*, *};

    pub(crate) fn rule(conditions: Vec<HttpCondition>, actions: Vec<HttpAction>) -> HttpRule {
        HttpRule {
            name: "Test".into(),
            enabled: true,
            matching: MatchMode::All,
            conditions,
            actions,
        }
    }

    pub(crate) fn when(field: HttpField, operator: HttpOperator, value: &str) -> HttpCondition {
        HttpCondition {
            field,
            name: "X-Name".into(),
            negated: false,
            operator,
            value: value.into(),
        }
    }

    fn exchange() -> Exchange {
        let header = |value: &str| Message {
            headers: vec![Header {
                name: "x-name".into(),
                value: value.into(),
            }],
            ..Message::default()
        };
        Exchange {
            id: 0,
            started_at: rustraven_core::Timestamp::from_micros(0),
            process: Some("curl.exe (1)".into()),
            tunnel: false,
            method: "GET".into(),
            url: "http://example.com/a/b?X-Name=a%20b".into(),
            host: "example.com".into(),
            path: "/a/b?X-Name=a%20b".into(),
            request: header("sent"),
            status: Some(404),
            response: Some(header("received")),
            state: ExchangeState::Active,
            timing: Timing {
                wait: Some(1_500_000),
                ..Timing::default()
            },
            highlight: None,
            hidden: false,
            changes: vec![],
            effects: vec![],
        }
    }

    #[test]
    fn conditions_look_at_every_part() {
        use HttpField as F;
        use HttpOperator as O;
        let exchange = exchange();
        let facts = Facts {
            exchange: &exchange,
            request_body: Some("Hello"),
            response_body: None,
        };
        for (field, operator, value) in [
            (F::Method, O::Equals, "get"),
            (F::Url, O::Matches, "http://*.com/*"),
            (F::Path, O::EndsWith, "/b"),
            (F::QueryParameter, O::Equals, "a b"),
            (F::Process, O::StartsWith, "curl"),
            (F::RequestHeader, O::Equals, "sent"),
            (F::RequestBody, O::Contains, "ell"),
            (F::Status, O::Greater, "399"),
            (F::ResponseHeader, O::Exists, ""),
            (F::WaitTime, O::Less, "1501"),
        ] {
            let mut condition = when(field, operator, value);
            assert_eq!(condition.holds(&facts), Some(true), "{field:?}");
            condition.negated = true;
            assert_eq!(condition.holds(&facts), Some(false), "{field:?}");
        }
        assert_eq!(
            when(F::ResponseBody, O::Contains, "a").holds(&facts),
            None,
            "a body that is not there decides nothing"
        );
    }

    #[test]
    fn actions_run_at_their_message_and_only_when_the_rule_holds() {
        let exchange = exchange();
        let facts = Facts {
            exchange: &exchange,
            request_body: None,
            response_body: None,
        };
        let mark = HttpAction::Highlight {
            color: Highlight::Red,
        };
        let rules = [
            rule(
                vec![when(HttpField::Status, HttpOperator::Equals, "404")],
                vec![mark.clone(), HttpAction::SetStatus { status: 200 }],
            ),
            rule(vec![], vec![HttpAction::Block, mark.clone()]),
            HttpRule {
                enabled: false,
                ..rule(vec![], vec![HttpAction::Hide])
            },
        ];
        let at = |stage| {
            let actions = decide(&rules, stage, &facts);
            actions.into_iter().map(|a| a.1).collect::<Vec<_>>()
        };
        assert_eq!(at(MessageKind::Request), [&HttpAction::Block, &mark]);
        assert_eq!(
            at(MessageKind::Response),
            [&mark, &HttpAction::SetStatus { status: 200 }]
        );
    }

    #[test]
    fn bodies_are_only_held_when_a_rule_needs_them() {
        let exchange = exchange();
        let facts = Facts {
            exchange: &exchange,
            request_body: None,
            response_body: None,
        };
        let replace = HttpAction::ReplaceBody {
            message: MessageKind::Response,
            find: "a".into(),
            replace: "b".into(),
        };
        let needs = |conditions, action| {
            needs_body(
                &[rule(conditions, vec![action])],
                MessageKind::Response,
                &facts,
            )
        };
        let host = |value| vec![when(HttpField::Host, HttpOperator::Equals, value)];
        assert!(needs(host("example.com"), replace.clone()));
        assert!(!needs(host("other.example"), replace));
        assert!(needs(
            vec![when(HttpField::ResponseBody, HttpOperator::Contains, "a")],
            HttpAction::Hide
        ));
        assert!(!needs(vec![], HttpAction::Hide));
    }

    #[test]
    fn mistakes_are_explained() {
        let problem = |conditions, action| {
            check(&[rule(conditions, vec![action])])
                .err()
                .unwrap_or_default()
        };
        let set = |name: &str, value: &str| HttpAction::SetHeader {
            message: MessageKind::Request,
            name: name.into(),
            value: value.into(),
        };
        assert_eq!(problem(vec![], set("X-A", "b")), "");
        assert!(problem(vec![], set("X A", "b")).contains("not a header name"));
        assert!(problem(vec![], set("X-A", "b\r\nX-B: c")).contains("not allowed"));
        assert!(problem(vec![], set("Content-Length", "1")).contains("proxy itself"));
        let status = when(HttpField::Status, HttpOperator::Greater, "a");
        assert!(problem(vec![status], HttpAction::Hide).contains("not a number"));
        let status = when(HttpField::Status, HttpOperator::Equals, "404");
        assert!(problem(vec![status], HttpAction::Block).contains("already sent"));
        assert!(problem(vec![], HttpAction::SetStatus { status: 99 }).contains("99"));
        assert!(check(&[rule(vec![], vec![])]).is_err());
    }
}
