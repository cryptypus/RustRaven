//! What the proxy recorded, and starting and stopping it.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, RwLock,
        atomic::{AtomicU32, AtomicU64, Ordering},
    },
    time::Instant,
};

use rustraven_core::Timestamp;
use rustraven_storage::{Database, StorageError};
use serde::{Deserialize, Serialize};
use tokio::{sync::oneshot, task::JoinSet};
use ts_rs::TS;

use super::{
    AuthorityInfo, BodyView, Exchange, ExchangeState, Header, HttpRule, MessageKind,
    authority::{Authority, Place},
    body, har,
    proxy::{Proxy, Setup, Target, header_map, system_tls},
    rules,
    windows_proxy::{WindowsProxy, start_guard},
};
use crate::{Filter, TrafficError};

pub const FIELDS: &[&str] = &[
    "host", "method", "status", "type", "process", "url", "header", "size", "time", "is", "rule",
];

/// More requests than this are passed on without being recorded.
const MAX_EXCHANGES: usize = 20_000;
const SETTINGS: &str = "http:settings";
/// Kept of each body.
pub(super) const KEPT_BODY: usize = 2 * 1024 * 1024;
const MAX_ROWS: usize = 2_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct HttpStatus {
    pub running: Option<RunningProxy>,
    /// As used the last time.
    pub settings: HttpSettings,
    /// `None` until the user creates one. HTTPS cannot be decrypted without it.
    pub authority: Option<AuthorityInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct HttpSettings {
    /// Zero for any free one.
    pub port: u16,
    /// Points Windows at the proxy while it runs, so that most programs use it.
    pub windows_proxy: bool,
    /// Hosts whose HTTPS is decrypted, with `*` for any text. A dash in front excludes.
    pub decrypt_hosts: Vec<String>,
}

impl Default for HttpSettings {
    fn default() -> Self {
        Self {
            port: 8888,
            windows_proxy: true,
            decrypt_hosts: Vec::new(),
        }
    }
}

/// A request that the user wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct ComposedRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<Header>,
    pub body: String,
}

/// Which recorded requests a rule would have applied to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RuleMatches {
    pub matching: u32,
    /// Depends on a body, which this does not look at.
    pub unsure: u32,
    pub total: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RunningProxy {
    #[ts(type = "number")]
    pub session: i64,
    /// What to enter as proxy in a program, such as `127.0.0.1:8888`.
    pub address: String,
    pub decrypt_hosts: Vec<String>,
    /// Whether Windows was pointed at the proxy.
    pub windows_proxy: bool,
    /// Every message of this kind is held.
    pub hold: Option<MessageKind>,
    /// So many requests came that new ones are not recorded any more.
    pub full: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct HttpSessionInfo {
    #[ts(type = "number")]
    pub id: i64,
    pub started_at: Timestamp,
    pub ended_at: Option<Timestamp>,
    #[ts(type = "number")]
    pub exchanges: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ExchangePage {
    /// Those that are new or changed since the given version. One that no longer fits the
    /// filter is in `removed`.
    pub exchanges: Vec<Exchange>,
    pub removed: Vec<u32>,
    #[ts(type = "number")]
    pub version: u64,
    pub total: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ExchangeDetail {
    pub exchange: Exchange,
    /// Decoded parameters of the address.
    pub query: Vec<Header>,
    pub request_body: BodyView,
    pub response_body: BodyView,
}

/// What to do with a message that a breakpoint holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "decision", rename_all = "snake_case", deny_unknown_fields)]
#[ts(export)]
pub enum BreakpointAnswer {
    Continue {
        /// `None` passes it on as it is.
        edited: Option<EditedMessage>,
    },
    /// Ends it. The program receives an error.
    Drop,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct EditedMessage {
    /// For a request.
    pub method: String,
    pub url: String,
    /// For a response.
    pub status: Option<u16>,
    pub headers: Vec<Header>,
    /// `None` leaves the body as it is.
    pub body: Option<String>,
}

pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Exchanges of one session in memory.
pub(super) struct Session {
    id: i64,
    database: Database,
    /// With the version of the last change, ordered by number. Numbers are not used again.
    exchanges: RwLock<Vec<(u64, Exchange)>>,
    next_id: AtomicU32,
    /// Deleted ones with the version of the deletion, so that lists can drop them.
    deleted: Mutex<Vec<(u64, u32)>>,
    version: AtomicU64,
    /// Those whose bodies are not saved yet.
    live: Mutex<HashMap<u32, Arc<Entry>>>,
    saves: Mutex<JoinSet<()>>,
}

/// An exchange while it takes place.
pub(super) struct Entry {
    session: Arc<Session>,
    /// `None` when the session is full, so that it is not recorded.
    id: Option<u32>,
    exchange: Mutex<Exchange>,
    bodies: Mutex<(Vec<u8>, Vec<u8>)>,
    paused: Mutex<Option<oneshot::Sender<BreakpointAnswer>>>,
    pub(super) began: Instant,
}

impl Session {
    pub(super) fn new(id: i64, database: Database) -> Self {
        Self {
            id,
            database,
            exchanges: RwLock::default(),
            next_id: AtomicU32::new(0),
            deleted: Mutex::default(),
            version: AtomicU64::new(0),
            live: Mutex::default(),
            saves: Mutex::default(),
        }
    }

    pub(super) fn add(self: &Arc<Self>, mut exchange: Exchange) -> Arc<Entry> {
        let mut all = self
            .exchanges
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        let id = (all.len() < MAX_EXCHANGES).then(|| self.next_id.fetch_add(1, Ordering::SeqCst));
        exchange.id = id.unwrap_or_default();
        let entry = Arc::new(Entry {
            session: Arc::clone(self),
            id,
            exchange: Mutex::new(exchange.clone()),
            bodies: Mutex::default(),
            paused: Mutex::default(),
            began: Instant::now(),
        });
        if let Some(id) = id {
            all.push((self.next_version(), exchange));
            lock(&self.live).insert(id, Arc::clone(&entry));
        }
        entry
    }

    /// Only called while `exchanges` is locked, so that versions appear in order.
    fn next_version(&self) -> u64 {
        self.version.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn is_full(&self) -> bool {
        self.len() >= MAX_EXCHANGES
    }

    fn len(&self) -> usize {
        let all = self.exchanges.read();
        all.unwrap_or_else(PoisonError::into_inner).len()
    }

    fn page(&self, filter: &Filter, after: u64) -> ExchangePage {
        let all = self
            .exchanges
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        let deleted = lock(&self.deleted);
        let changed = all.iter().map(|(version, e)| (*version, e.id, Some(e)));
        let gone = deleted.iter().map(|(version, id)| (*version, *id, None));
        let mut news: Vec<_> = changed.chain(gone).filter(|(v, ..)| *v > after).collect();
        // Oldest changes first, so that a cut list goes on where it ended.
        news.sort_by_key(|(version, ..)| *version);
        let mut page = ExchangePage {
            exchanges: Vec::new(),
            removed: Vec::new(),
            version: after,
            total: all.len() as u32,
        };
        for (version, id, exchange) in news {
            if page.exchanges.len() == MAX_ROWS {
                break;
            }
            page.version = version;
            match exchange.filter(|e| matches(e, filter)) {
                Some(exchange) => page.exchanges.push(exchange.clone()),
                None => page.removed.push(id),
            }
        }
        page
    }

    fn contains(&self, id: u32) -> bool {
        let all = self.exchanges.read();
        let all = all.unwrap_or_else(PoisonError::into_inner);
        all.binary_search_by_key(&id, |(_, e)| e.id).is_ok()
    }

    /// Deletes finished exchanges and returns how many. Those that still take place stay.
    async fn delete(&self, ids: &[u32]) -> Result<u32, StorageError> {
        let wanted: HashSet<u32> = ids.iter().copied().collect();
        let gone: Vec<u32> = {
            let mut all = self
                .exchanges
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            let mut gone = Vec::new();
            all.retain(|(_, exchange)| {
                let delete = wanted.contains(&exchange.id) && exchange.is_finished();
                if delete {
                    gone.push(exchange.id);
                }
                !delete
            });
            let mut deleted = lock(&self.deleted);
            deleted.extend(gone.iter().map(|id| (self.next_version(), *id)));
            gone
        };
        lock(&self.live).retain(|id, _| !gone.contains(id));
        self.database.delete_http_exchanges(self.id, &gone).await?;
        Ok(gone.len() as u32)
    }

    /// Waits until everything is stored.
    async fn close(&self) {
        let left: Vec<_> = lock(&self.live).values().cloned().collect();
        for entry in left {
            entry.finish(Some("The proxy was stopped"));
        }
        let saves = std::mem::take(&mut *lock(&self.saves));
        saves.join_all().await;
    }
}

impl Entry {
    pub(super) fn id(&self) -> Option<u32> {
        self.id
    }

    pub(super) fn update(&self, change: impl FnOnce(&mut Exchange)) {
        let mut exchange = lock(&self.exchange);
        change(&mut exchange);
        let Some(id) = self.id else {
            return;
        };
        let session = &self.session;
        let mut all = session
            .exchanges
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        if let Ok(place) = all.binary_search_by_key(&id, |(_, e)| e.id) {
            all[place] = (session.next_version(), exchange.clone());
        }
    }

    /// What was kept of the request's body.
    pub(super) fn request_body(&self) -> Vec<u8> {
        lock(&self.bodies).0.clone()
    }

    pub(super) fn exchange(&self) -> Exchange {
        lock(&self.exchange).clone()
    }

    /// Notes a part of a body on its way.
    pub(super) fn capture(&self, side: MessageKind, data: &[u8]) {
        let mut bodies = lock(&self.bodies);
        let kept = match side {
            MessageKind::Request => &mut bodies.0,
            MessageKind::Response => &mut bodies.1,
        };
        let room = KEPT_BODY.saturating_sub(kept.len()).min(data.len());
        kept.extend_from_slice(&data[..room]);
        let mut exchange = lock(&self.exchange);
        let message = match side {
            MessageKind::Request => Some(&mut exchange.request),
            MessageKind::Response => exchange.response.as_mut(),
        };
        if let Some(message) = message {
            message.body_bytes += data.len() as u64;
            message.body_cut |= room < data.len();
        }
    }

    /// Forgets what was captured, because the body was replaced.
    pub(super) fn reset_body(&self, side: MessageKind) {
        let mut bodies = lock(&self.bodies);
        let mut exchange = lock(&self.exchange);
        let message = match side {
            MessageKind::Request => {
                bodies.0.clear();
                Some(&mut exchange.request)
            }
            MessageKind::Response => {
                bodies.1.clear();
                exchange.response.as_mut()
            }
        };
        if let Some(message) = message {
            message.body_bytes = 0;
            message.body_cut = false;
        }
    }

    /// Ends the exchange, well or with a reason, and stores it. Only the first call counts.
    pub(super) fn finish(self: &Arc<Self>, failure: Option<&str>) {
        if lock(&self.exchange).is_finished() {
            return;
        }
        let total = self.began.elapsed().as_micros() as u64;
        self.update(|exchange| {
            exchange.timing.total = Some(total);
            exchange.state = match failure {
                None => ExchangeState::Done,
                Some(reason) => ExchangeState::Failed {
                    reason: reason.to_owned(),
                },
            };
        });
        let (Some(id), Ok(_)) = (self.id, tokio::runtime::Handle::try_current()) else {
            return;
        };
        let entry = Arc::clone(self);
        let mut saves = lock(&self.session.saves);
        while saves.try_join_next().is_some() {}
        saves.spawn(async move {
            let session = &entry.session;
            if !session.contains(id) {
                return;
            }
            let exchange = entry.exchange();
            let (request, response) = lock(&entry.bodies).clone();
            let saved = match serde_json::to_string(&exchange) {
                Ok(details) => session
                    .database
                    .save_http_exchange(session.id, id, &details, &request, &response)
                    .await
                    .map_err(|e| e.to_string()),
                Err(error) => Err(error.to_string()),
            };
            match saved {
                Ok(()) => {
                    lock(&session.live).remove(&id);
                    // The user may have deleted it while it was being saved.
                    if !session.contains(id)
                        && let Err(error) = session
                            .database
                            .delete_http_exchanges(session.id, &[id])
                            .await
                    {
                        tracing::error!(%error, "a deleted request could not be removed");
                    }
                }
                // Stays in memory, where it can still be read.
                Err(error) => tracing::error!(%error, "a request could not be saved"),
            }
        });
    }

    /// Holds the exchange until the user decides, or until the proxy stops.
    pub(super) async fn pause(&self, state: ExchangeState) -> BreakpointAnswer {
        let unchanged = BreakpointAnswer::Continue { edited: None };
        if self.id.is_none() {
            return unchanged;
        }
        let (sender, receiver) = oneshot::channel();
        *lock(&self.paused) = Some(sender);
        self.update(|exchange| exchange.state = state);
        let answer = receiver.await.unwrap_or(unchanged);
        self.update(|exchange| exchange.state = ExchangeState::Active);
        answer
    }
}

fn matches(exchange: &Exchange, filter: &Filter) -> bool {
    filter.matches(|field| {
        let response = exchange.response.as_ref();
        let headers = exchange
            .request
            .headers
            .iter()
            .chain(response.into_iter().flat_map(|r| &r.headers));
        match field {
            Some("host") => vec![exchange.host.clone()],
            Some("method") => vec![exchange.method.clone()],
            Some("status") => exchange.status.iter().map(u16::to_string).collect(),
            Some("type") => {
                let kind = response.and_then(|r| r.header("content-type"));
                kind.map(str::to_owned).into_iter().collect()
            }
            Some("process") => exchange.process.iter().cloned().collect(),
            Some("url") => vec![exchange.url.clone()],
            Some("header") => headers
                .map(|h| format!("{}: {}", h.name, h.value))
                .collect(),
            Some("rule") => exchange
                .effects
                .iter()
                .filter_map(|e| e.rule.clone())
                .collect(),
            Some("size") => vec![response.map_or(0, |r| r.body_bytes).to_string()],
            Some("time") => {
                let total = exchange.timing.total;
                total
                    .map(|us| (us / 1_000).to_string())
                    .into_iter()
                    .collect()
            }
            Some("is") => {
                let mut kinds = Vec::new();
                if exchange.tunnel {
                    kinds.push("tunnel");
                }
                if matches!(exchange.state, ExchangeState::Failed { .. }) {
                    kinds.push("failed");
                }
                if matches!(
                    exchange.state,
                    ExchangeState::RequestPaused | ExchangeState::ResponsePaused
                ) {
                    kinds.push("paused");
                }
                if exchange.effects.iter().any(|e| e.part.is_some()) {
                    kinds.push("changed");
                }
                if exchange.highlight.is_some() {
                    kinds.push("highlighted");
                }
                if exchange.hidden {
                    kinds.push("hidden");
                }
                kinds.into_iter().map(str::to_owned).collect()
            }
            _ => vec![format!(
                "{} {} {} {}",
                exchange.method,
                exchange.url,
                exchange.process.as_deref().unwrap_or_default(),
                match &exchange.state {
                    ExchangeState::Failed { reason } => reason,
                    _ => "",
                }
            )],
        }
    })
}

struct Running {
    proxy: Proxy,
    session: Arc<Session>,
    settings: HttpSettings,
}

pub struct HttpInspector {
    database: Database,
    folder: PathBuf,
    /// The program to start as guard of the Windows proxy.
    guard: Option<PathBuf>,
    windows: Arc<WindowsProxy>,
    place: Place,
    authority: Mutex<Option<Arc<Authority>>>,
    rules: Arc<RwLock<Arc<Vec<HttpRule>>>>,
    running: tokio::sync::Mutex<Option<Running>>,
    opened: Mutex<Option<Arc<Session>>>,
}

impl HttpInspector {
    /// `folder` holds the certificate authority, if the user creates one.
    pub async fn new(database: Database, folder: PathBuf) -> Result<Self, StorageError> {
        let rules = database
            .http_rules()
            .await?
            .iter()
            .filter_map(|rule| serde_json::from_str(rule).ok())
            .collect();
        let windows = Arc::new(WindowsProxy::new(&folder));
        if let Err(error) = windows.recover() {
            tracing::error!(%error, "the earlier proxy of Windows could not be put back");
        }
        let place = Place::new(folder.clone());
        let authority = place.load().unwrap_or_else(|error| {
            tracing::warn!(%error, "the inspection certificate cannot be used");
            None
        });
        Ok(Self {
            database,
            folder,
            guard: None,
            windows,
            place,
            authority: Mutex::new(authority.map(Arc::new)),
            rules: Arc::new(RwLock::new(Arc::new(rules))),
            running: tokio::sync::Mutex::default(),
            opened: Mutex::default(),
        })
    }

    /// Uses this program to put the proxy of Windows back if RustRaven crashes. It has to
    /// call [`super::run_proxy_guard`] when it starts.
    pub fn guarded_by(mut self, program: PathBuf) -> Self {
        self.guard = Some(program);
        self
    }

    async fn settings(&self) -> HttpSettings {
        let stored = self.database.bookmark(SETTINGS).await.ok().flatten();
        stored
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub async fn status(&self) -> Result<HttpStatus, TrafficError> {
        let running = self.running.lock().await;
        let authority = lock(&self.authority).clone();
        Ok(HttpStatus {
            settings: self.settings().await,
            running: running.as_ref().map(|r| RunningProxy {
                session: r.session.id,
                address: r.proxy.address().to_string(),
                decrypt_hosts: r.settings.decrypt_hosts.clone(),
                windows_proxy: r.settings.windows_proxy,
                hold: *lock(&r.proxy.switches().hold),
                full: r.session.is_full(),
            }),
            authority: authority.map(|a| a.info(&self.place)).transpose()?,
        })
    }

    /// Waits for programs on this computer only. HTTPS of the chosen hosts is decrypted,
    /// all other HTTPS is passed on unread.
    pub async fn start(&self, settings: HttpSettings) -> Result<(), TrafficError> {
        self.start_with(settings, system_tls()?).await
    }

    async fn start_with(
        &self,
        mut settings: HttpSettings,
        tls: rustls::ClientConfig,
    ) -> Result<(), TrafficError> {
        let mut running = self.running.lock().await;
        if running.is_some() {
            return Err(TrafficError::Invalid("The proxy is running already".into()));
        }
        let authority = self.check(&mut settings)?;
        let id = Timestamp::now().as_micros();
        let session = Arc::new(Session::new(id, self.database.clone()));
        let setup = Setup {
            authority: authority.filter(|_| !settings.decrypt_hosts.is_empty()),
            decrypt_hosts: settings.decrypt_hosts.clone(),
            upstream: None,
            tls,
        };
        // Nobody types the number when Windows tells it to the programs.
        let any = settings.windows_proxy;
        let shared = (Arc::clone(&session), Arc::clone(&self.rules));
        let proxy = Proxy::start(settings.port, any, shared.0, shared.1, setup).await?;
        if let Err(error) = self.database.start_http_session(id).await {
            proxy.stop().await;
            return Err(error.into());
        }
        if settings.windows_proxy
            && let Err(error) = self.take_windows(&proxy).await
        {
            proxy.stop().await;
            self.database.end_http_session(id).await?;
            return Err(error);
        }
        self.remember(&settings).await?;
        *lock(&self.opened) = Some(Arc::clone(&session));
        *running = Some(Running {
            proxy,
            session,
            settings,
        });
        Ok(())
    }

    /// Tidies the list of hosts, and explains what is wrong with it.
    fn check(&self, settings: &mut HttpSettings) -> Result<Option<Arc<Authority>>, TrafficError> {
        let decrypt_hosts: Vec<String> = settings
            .decrypt_hosts
            .iter()
            .map(|host| host.trim().to_lowercase())
            .filter(|host| !host.is_empty())
            .collect();
        if let Some(host) = decrypt_hosts
            .iter()
            .find(|h| h.contains(['/', ':', ' ']) && !h.starts_with(['[', '-']))
        {
            return Err(TrafficError::Invalid(format!(
                "“{host}” is not a host. Enter only its name, such as example.com or *.example.com"
            )));
        }
        let authority = lock(&self.authority).clone();
        if !decrypt_hosts.is_empty() && authority.is_none() {
            return Err(TrafficError::Invalid(
                "Create a certificate first, or leave the list of hosts to decrypt empty".into(),
            ));
        }
        settings.decrypt_hosts = decrypt_hosts;
        Ok(authority)
    }

    /// Changes the settings for the next start, or at once if the proxy runs.
    pub async fn configure(&self, mut settings: HttpSettings) -> Result<(), TrafficError> {
        self.check(&mut settings)?;
        if self.running.lock().await.is_some() {
            self.stop().await?;
            return self.start(settings).await;
        }
        self.remember(&settings).await
    }

    async fn remember(&self, settings: &HttpSettings) -> Result<(), TrafficError> {
        if let Ok(text) = serde_json::to_string(settings) {
            self.database.set_bookmark(SETTINGS, &text).await?;
        }
        Ok(())
    }

    async fn take_windows(&self, proxy: &Proxy) -> Result<(), TrafficError> {
        let address = proxy.address().to_string();
        let windows = Arc::clone(&self.windows);
        let guard = self
            .guard
            .clone()
            .map(|program| (program, self.folder.clone()));
        let upstream = tokio::task::spawn_blocking(move || {
            let upstream = windows.take(&address)?;
            if let Some((program, folder)) = guard
                && let Err(error) = start_guard(&program, &folder)
            {
                tracing::warn!(%error, "the guard of the Windows proxy did not start");
            }
            Ok::<_, TrafficError>(upstream)
        })
        .await
        .map_err(|e| TrafficError::Invalid(e.to_string()))??;
        if let Some(upstream) = upstream {
            proxy.go_through(upstream);
        }
        Ok(())
    }

    /// Ends all connections and stores what was recorded.
    pub async fn stop(&self) -> Result<(), TrafficError> {
        let Some(running) = self.running.lock().await.take() else {
            return Ok(());
        };
        // First of all, so that programs do not ask a proxy that is gone.
        let windows = Arc::clone(&self.windows);
        let restored = if running.settings.windows_proxy {
            tokio::task::spawn_blocking(move || windows.give_back())
                .await
                .map_err(|e| TrafficError::Invalid(e.to_string()))
                .flatten()
        } else {
            Ok(())
        };
        running.proxy.stop().await;
        running.session.close().await;
        self.database.end_http_session(running.session.id).await?;
        restored
    }

    /// Finished sessions, latest first.
    pub async fn sessions(&self) -> Result<Vec<HttpSessionInfo>, TrafficError> {
        let running = self.running.lock().await.as_ref().map(|r| r.session.id);
        let rows = self.database.http_sessions().await?;
        Ok(rows
            .into_iter()
            .filter(|row| Some(row.id) != running)
            .map(|row| HttpSessionInfo {
                id: row.id,
                started_at: Timestamp::from_micros(row.id),
                ended_at: row.ended_at.map(Timestamp::from_micros),
                exchanges: row.exchanges,
            })
            .collect())
    }

    pub async fn delete(&self, session: i64) -> Result<(), TrafficError> {
        let running = self.running.lock().await;
        if running.as_ref().is_some_and(|r| r.session.id == session) {
            return Err(TrafficError::Invalid("Stop the proxy first".into()));
        }
        lock(&self.opened).take_if(|s| s.id == session);
        Ok(self.database.delete_http_session(session).await?)
    }

    /// Deletes single requests for good and returns how many. Those that still take place
    /// stay. A finished session that becomes empty is deleted as well.
    pub async fn delete_requests(&self, session: i64, ids: &[u32]) -> Result<u32, TrafficError> {
        let found = self.session(session).await?;
        let deleted = found.delete(ids).await?;
        let running = self.running.lock().await;
        let live = running.as_ref().is_some_and(|r| r.session.id == session);
        if !live && found.len() == 0 {
            lock(&self.opened).take_if(|s| s.id == session);
            self.database.delete_http_session(session).await?;
        }
        Ok(deleted)
    }

    async fn session(&self, id: i64) -> Result<Arc<Session>, TrafficError> {
        if let Some(session) = lock(&self.opened).as_ref().filter(|s| s.id == id) {
            return Ok(Arc::clone(session));
        }
        if let Some(running) = &*self.running.lock().await
            && running.session.id == id
        {
            return Ok(Arc::clone(&running.session));
        }
        let rows = self.database.http_exchanges(id).await?;
        if rows.is_empty() {
            return Err(TrafficError::Missing("The session"));
        }
        let session = Session::new(id, self.database.clone());
        // One that could not be saved leaves a gap, so the number is not the position.
        let exchanges: Vec<_> = rows
            .iter()
            .filter_map(|row| serde_json::from_str(row).ok())
            .map(|exchange| (session.next_version(), exchange))
            .collect();
        *session
            .exchanges
            .write()
            .unwrap_or_else(PoisonError::into_inner) = exchanges;
        let session = Arc::new(session);
        *lock(&self.opened) = Some(Arc::clone(&session));
        Ok(session)
    }

    /// Exchanges that changed after `after`, a version from an earlier page.
    pub async fn list(
        &self,
        session: i64,
        filter: &str,
        after: u64,
    ) -> Result<ExchangePage, TrafficError> {
        let filter = parse(filter)?;
        Ok(self.session(session).await?.page(&filter, after))
    }

    async fn recorded(
        &self,
        session: i64,
        id: u32,
    ) -> Result<(Exchange, (Vec<u8>, Vec<u8>)), TrafficError> {
        let session = self.session(session).await?;
        let live = lock(&session.live).get(&id).cloned();
        if let Some(entry) = live {
            return Ok((entry.exchange(), lock(&entry.bodies).clone()));
        }
        let kept = {
            let all = session.exchanges.read();
            let all = all.unwrap_or_else(PoisonError::into_inner);
            all.iter().find(|(_, e)| e.id == id).map(|e| e.1.clone())
        };
        let exchange = kept.ok_or(TrafficError::Missing("The request"))?;
        let bodies = self.database.http_bodies(session.id, id).await?;
        Ok((exchange, bodies))
    }

    pub async fn get(&self, session: i64, id: u32) -> Result<ExchangeDetail, TrafficError> {
        let (exchange, (request, response)) = self.recorded(session, id).await?;
        let query = rules::query(&exchange.path).into_iter();
        Ok(ExchangeDetail {
            query: query.map(|(name, value)| Header { name, value }).collect(),
            request_body: body::view(&exchange.request, &request),
            response_body: body::view(
                exchange.response.as_ref().unwrap_or(&exchange.request),
                &response,
            ),
            exchange,
        })
    }

    /// Lets a held message go on.
    pub async fn answer(&self, id: u32, answer: BreakpointAnswer) -> Result<(), TrafficError> {
        if let BreakpointAnswer::Continue {
            edited: Some(edited),
        } = &answer
        {
            check_edit(edited).map_err(TrafficError::Invalid)?;
        }
        let running = self.running.lock().await;
        let entry = running
            .as_ref()
            .and_then(|r| lock(&r.session.live).get(&id).cloned());
        let sender = entry.and_then(|entry| lock(&entry.paused).take());
        // The program may have given up while the user was deciding.
        sender
            .and_then(|sender| sender.send(answer).ok())
            .ok_or(TrafficError::Missing("The held message"))
    }

    /// Holds every request, every response, or neither.
    pub async fn hold(&self, message: Option<MessageKind>) -> Result<(), TrafficError> {
        let running = self.running.lock().await;
        let running = running.as_ref().ok_or_else(not_running)?;
        *lock(&running.proxy.switches().hold) = message;
        Ok(())
    }

    /// Sends a request that the user wrote and returns its number in the running session.
    pub async fn compose(&self, request: ComposedRequest) -> Result<u32, TrafficError> {
        let running = self.running.lock().await;
        let proxy = &running.as_ref().ok_or_else(not_running)?.proxy;
        let ComposedRequest {
            method,
            url,
            headers,
            body,
        } = request;
        proxy
            .compose(
                &method,
                &url,
                headers,
                body.into_bytes(),
                "Sent by the composer",
            )
            .map_err(TrafficError::Invalid)
    }

    /// Sends a recorded request again, exactly as it was.
    pub async fn replay(&self, session: i64, id: u32) -> Result<u32, TrafficError> {
        let (exchange, (body, _)) = self.recorded(session, id).await?;
        if exchange.tunnel {
            return Err(TrafficError::Invalid(
                "An encrypted connection cannot be sent again".into(),
            ));
        }
        if exchange.request.body_cut {
            return Err(TrafficError::Invalid(
                "The body was too large to keep, so the request cannot be sent again".into(),
            ));
        }
        let running = self.running.lock().await;
        let proxy = &running.as_ref().ok_or_else(not_running)?.proxy;
        let headers = exchange.request.headers;
        proxy
            .compose(&exchange.method, &exchange.url, headers, body, "Sent again")
            .map_err(TrafficError::Invalid)
    }

    /// Counts the recorded requests that a rule would have applied to.
    pub async fn try_rule(
        &self,
        session: i64,
        rule: &HttpRule,
    ) -> Result<RuleMatches, TrafficError> {
        let session = self.session(session).await?;
        let all = session.exchanges.read();
        let all = all.unwrap_or_else(PoisonError::into_inner);
        let mut found = RuleMatches {
            matching: 0,
            unsure: 0,
            total: all.len() as u32,
        };
        for (_, exchange) in &*all {
            match rules::fits(rule, exchange) {
                Some(true) => found.matching += 1,
                Some(false) => {}
                None => found.unsure += 1,
            }
        }
        Ok(found)
    }

    pub fn rules(&self) -> Vec<HttpRule> {
        let rules = self.rules.read().unwrap_or_else(PoisonError::into_inner);
        rules.to_vec()
    }

    /// Replaces all rules. They apply to requests that begin afterwards.
    pub async fn save_rules(&self, rules: Vec<HttpRule>) -> Result<(), TrafficError> {
        rules::check(&rules).map_err(TrafficError::Invalid)?;
        let texts: Vec<_> = rules
            .iter()
            .filter_map(|rule| serde_json::to_string(rule).ok())
            .collect();
        self.database.save_http_rules(&texts).await?;
        *self.rules.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(rules);
        Ok(())
    }

    /// Writes exchanges to a new HAR file in `folder`: the given ones, or all that fit the
    /// filter.
    pub async fn export(
        &self,
        session: i64,
        filter: &str,
        ids: Option<&[u32]>,
        folder: &Path,
    ) -> Result<PathBuf, TrafficError> {
        let filter = parse(filter)?;
        let session = self.session(session).await?;
        let chosen: Vec<_> = {
            let all = session.exchanges.read();
            let all = all.unwrap_or_else(PoisonError::into_inner);
            all.iter()
                .map(|(_, exchange)| exchange)
                .filter(|e| e.is_finished())
                .filter(|e| ids.map_or_else(|| matches(e, &filter), |ids| ids.contains(&e.id)))
                .cloned()
                .collect()
        };
        let mut entries = Vec::new();
        for exchange in chosen {
            let live = lock(&session.live).get(&exchange.id).cloned();
            let (request, response) = match live {
                Some(entry) => lock(&entry.bodies).clone(),
                None => self.database.http_bodies(session.id, exchange.id).await?,
            };
            entries.push(har::entry(&exchange, &request, &response));
        }
        let path = folder.join(format!(
            "rustraven-http-{}.har",
            crate::packets::file_time()
        ));
        let content = serde_json::to_vec_pretty(&har::document(entries))
            .map_err(|e| TrafficError::Invalid(e.to_string()))?;
        let target = path.clone();
        tokio::task::spawn_blocking(move || {
            let mut file = std::fs::File::create_new(target)?;
            std::io::Write::write_all(&mut file, &content)
        })
        .await
        .map_err(|e| TrafficError::Invalid(e.to_string()))??;
        Ok(path)
    }

    /// Creates the certificate for decrypting HTTPS. No program trusts it yet.
    pub async fn create_authority(&self) -> Result<(), TrafficError> {
        let mut authority = lock(&self.authority);
        if authority.is_some() {
            return Err(TrafficError::Invalid(
                "There is a certificate already".into(),
            ));
        }
        *authority = Some(Arc::new(self.place.create()?));
        Ok(())
    }

    /// Asks Windows to trust the certificate for this user. Windows asks the user.
    pub async fn trust_authority(&self) -> Result<(), TrafficError> {
        let certificate = self.certificate()?;
        blocking(move || rustraven_platform::trust_certificate(&certificate)).await
    }

    /// Removes the certificate from Windows and deletes its key.
    pub async fn remove_authority(&self) -> Result<(), TrafficError> {
        let running = self.running.lock().await;
        if running
            .as_ref()
            .is_some_and(|r| !r.settings.decrypt_hosts.is_empty())
        {
            return Err(TrafficError::Invalid("Stop the proxy first".into()));
        }
        let certificate = self.certificate()?;
        // First Windows, because without the certificate it could not be found there.
        blocking(move || rustraven_platform::distrust_certificate(&certificate)).await?;
        self.place.delete()?;
        *lock(&self.authority) = None;
        Ok(())
    }

    fn certificate(&self) -> Result<Vec<u8>, TrafficError> {
        let authority = lock(&self.authority);
        let authority = authority.as_ref();
        authority
            .map(|a| a.certificate().to_vec())
            .ok_or(TrafficError::Missing("The certificate"))
    }
}

fn not_running() -> TrafficError {
    TrafficError::Invalid("Start capturing first".into())
}

async fn blocking(
    work: impl FnOnce() -> Result<(), rustraven_platform::PlatformError> + Send + 'static,
) -> Result<(), TrafficError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| TrafficError::Certificate(e.to_string()))??;
    Ok(())
}

fn parse(filter: &str) -> Result<Filter, TrafficError> {
    Filter::parse(filter, FIELDS).map_err(|e| TrafficError::Invalid(e.to_string()))
}

fn check_edit(edited: &EditedMessage) -> Result<(), String> {
    match edited.status {
        Some(status) if !(200..=599).contains(&status) => {
            return Err(format!("{status} is not a status from 200 to 599"));
        }
        Some(_) => {}
        None => {
            Target::parse(&edited.url)?;
            if hyper::Method::from_bytes(edited.method.as_bytes()).is_err() {
                return Err(format!("“{}” is not a method", edited.method));
            }
        }
    }
    header_map(&edited.headers).map(|_| ())
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
