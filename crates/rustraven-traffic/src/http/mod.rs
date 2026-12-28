//! A proxy on this computer for programs that the user points at it.
//!
//! HTTPS is only decrypted for hosts the user names, and only by programs that trust the
//! certificate authority the user created for it. The certificate of the real server is
//! always checked, and nothing can turn that off.

mod authority;
mod body;
mod exchange;
mod har;
mod proxy;
mod rules;
mod session;
mod windows_proxy;

pub use authority::AuthorityInfo;
pub use body::{BodyContent, BodyView};
pub use exchange::{
    ChangedPart, Effect, Exchange, ExchangeState, Header, Highlight, Message, Timing,
};
pub use rules::{
    HttpAction, HttpCondition, HttpField, HttpOperator, HttpRule, MatchMode, MessageKind,
};
pub use session::{
    BreakpointAnswer, ComposedRequest, EditedMessage, ExchangeDetail, ExchangePage, FIELDS,
    HttpInspector, HttpSessionInfo, HttpSettings, HttpStatus, RuleMatches, RunningProxy,
};
pub use windows_proxy::run_proxy_guard;
