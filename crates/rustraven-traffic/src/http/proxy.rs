//! Accepts connections from programs on this computer and passes on what they send.

use std::{
    collections::HashSet,
    net::{Ipv4Addr, SocketAddr},
    pin::Pin,
    sync::{Arc, Mutex, OnceLock, PoisonError, RwLock},
    task::{Context, Poll, ready},
    time::{Duration, Instant},
};

use http_body_util::{BodyExt, Full, combinators::UnsyncBoxBody};
use hyper::{
    HeaderMap, Method, Request, Response, StatusCode, Uri,
    body::{Body as HttpBody, Bytes, Frame, Incoming, SizeHint},
    client::conn::http1::SendRequest,
    header::{self, HeaderName, HeaderValue},
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use rustls::pki_types::ServerName;
use rustls_platform_verifier::BuilderVerifierExt;
use rustraven_core::Timestamp;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, copy_bidirectional},
    net::{TcpListener, TcpStream},
    task::{JoinHandle, JoinSet},
    time::timeout,
};
use tokio_rustls::{TlsAcceptor, TlsConnector};

use super::{
    BreakpointAnswer, ChangedPart, Effect, Exchange, ExchangeState, Header, HttpAction, HttpRule,
    Message, MessageKind, Timing,
    authority::{Authority, provider},
    body::unpack,
    rules::{Facts, decide, is_managed_header, needs_body, set_header},
    session::{EditedMessage, Entry, Session, lock},
};
use crate::{TrafficError, filter::glob};

type BoxError = Box<dyn std::error::Error + Send + Sync>;
type Body = UnsyncBoxBody<Bytes, BoxError>;
type SharedRules = Arc<RwLock<Arc<Vec<HttpRule>>>>;

const CONNECT_TIME: Duration = Duration::from_secs(20);
/// Larger bodies flow through without being changed.
const HELD_BODY: usize = 16 * 1024 * 1024;

/// Checks servers the way Windows does. There is no way to accept a bad certificate.
pub(super) fn system_tls() -> Result<rustls::ClientConfig, TrafficError> {
    let failed = |error: rustls::Error| TrafficError::Certificate(error.to_string());
    let mut config = rustls::ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(failed)?
        .with_platform_verifier()
        .map_err(failed)?
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(config)
}

/// Connections that run on their own and end with the proxy.
#[derive(Default)]
struct Tasks(Mutex<JoinSet<()>>);

impl Tasks {
    fn spawn(&self, task: impl Future<Output = ()> + Send + 'static) {
        let mut tasks = lock(&self.0);
        while tasks.try_join_next().is_some() {}
        tasks.spawn(task);
    }
}

pub(super) struct Proxy {
    address: SocketAddr,
    accept: JoinHandle<()>,
    shared: Arc<Shared>,
}

/// A proxy that requests had to use before, such as that of a company.
#[derive(Debug, Clone)]
pub(super) struct Upstream {
    http: Option<Target>,
    https: Option<Target>,
    bypass: Vec<String>,
}

impl Upstream {
    /// Reads what Windows has stored: one server, or one for each protocol.
    pub(super) fn parse(server: &str, bypass: &str) -> Result<Option<Self>, String> {
        let target = |text: &str| {
            let text = text.trim().trim_start_matches("http://");
            Target::parse(&format!("http://{text}/"))
                .map(|(target, _)| target)
                .map_err(|_| format!("The proxy of Windows, {text}, cannot be used"))
        };
        let mut found = Self {
            http: None,
            https: None,
            bypass: bypass.split(';').map(|b| b.trim().to_lowercase()).collect(),
        };
        for part in server.split([';', ' ']).filter(|part| !part.is_empty()) {
            match part.split_once('=') {
                None => {
                    found.http = Some(target(part)?);
                    found.https = Some(target(part)?);
                }
                Some(("http", address)) => found.http = Some(target(address)?),
                Some(("https", address)) => found.https = Some(target(address)?),
                Some(_) => {}
            }
        }
        Ok((found.http.is_some() || found.https.is_some()).then_some(found))
    }

    pub(super) fn serves(&self, host: &str) -> bool {
        let local = matches!(host, "localhost" | "127.0.0.1" | "::1");
        !local
            && !self.bypass.iter().any(|pattern| match pattern.as_str() {
                "<local>" => !host.contains('.'),
                pattern => glob(pattern, host),
            })
    }

    fn server(&self, target: &Target) -> Option<&Target> {
        let server = if target.secure {
            &self.https
        } else {
            &self.http
        };
        server.as_ref().filter(|_| self.serves(&target.host))
    }
}

/// What the user can change while the proxy runs.
#[derive(Default)]
pub(super) struct Switches {
    /// Holds every request or response, like a rule for all of them.
    pub(super) hold: Mutex<Option<MessageKind>>,
}

/// How the proxy treats connections.
pub(super) struct Setup {
    pub(super) authority: Option<Arc<Authority>>,
    pub(super) decrypt_hosts: Vec<String>,
    pub(super) upstream: Option<Upstream>,
    pub(super) tls: rustls::ClientConfig,
}

struct Shared {
    port: u16,
    session: Arc<Session>,
    rules: SharedRules,
    authority: Option<Arc<Authority>>,
    decrypt_hosts: Vec<String>,
    /// Programs that did not accept the certificate, with the host. They are left alone.
    refused: Mutex<HashSet<(Option<String>, String)>>,
    upstream: OnceLock<Upstream>,
    switches: Switches,
    tls: TlsConnector,
    tasks: Tasks,
}

/// One connection of a program, or the decrypted content of one.
struct Client {
    process: Option<String>,
    /// Host and port of the encrypted connection that was opened.
    secure: Option<(String, u16)>,
    server: tokio::sync::Mutex<Option<(Target, SendRequest<Body>)>>,
}

/// Where a request goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Target {
    secure: bool,
    host: String,
    port: u16,
}

impl Target {
    fn new(secure: bool, host: &str, port: Option<u16>) -> Self {
        Self {
            secure,
            host: host.trim_matches(['[', ']']).to_ascii_lowercase(),
            port: port.unwrap_or(if secure { 443 } else { 80 }),
        }
    }

    pub(super) fn parse(url: &str) -> Result<(Self, Uri), String> {
        let wrong = || format!("“{url}” is not a complete web address");
        let uri: Uri = url.parse().map_err(|_| wrong())?;
        let secure = match uri.scheme_str() {
            Some("http") => false,
            Some("https") => true,
            _ => return Err(wrong()),
        };
        let host = uri.host().filter(|h| !h.is_empty()).ok_or_else(wrong)?;
        Ok((Self::new(secure, host, uri.port_u16()), uri))
    }

    fn bracketed(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        }
    }

    /// As used in a `Host` header, without a port that goes without saying.
    fn authority(&self) -> String {
        let host = self.bracketed();
        match (self.secure, self.port) {
            (true, 443) | (false, 80) => host,
            (_, port) => format!("{host}:{port}"),
        }
    }
}

impl Proxy {
    pub(super) async fn start(
        port: u16,
        or_any: bool,
        session: Arc<Session>,
        rules: SharedRules,
        setup: Setup,
    ) -> Result<Self, TrafficError> {
        // Only this computer can connect to this address.
        let mut listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await;
        if or_any && listener.is_err() {
            listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await;
        }
        let listener = listener.map_err(|error| {
            TrafficError::Invalid(format!("Port {port} cannot be used: {error}"))
        })?;
        let address = listener.local_addr()?;
        let shared = Arc::new(Shared {
            port: address.port(),
            session,
            rules,
            authority: setup.authority,
            decrypt_hosts: setup.decrypt_hosts,
            refused: Mutex::default(),
            upstream: setup.upstream.map(OnceLock::from).unwrap_or_default(),
            switches: Switches::default(),
            tls: TlsConnector::from(Arc::new(setup.tls)),
            tasks: Tasks::default(),
        });
        let accepting = Arc::clone(&shared);
        let accept = tokio::spawn(async move {
            loop {
                match listener.accept().await {
                    Ok((stream, peer)) => {
                        let shared = Arc::clone(&accepting);
                        accepting.tasks.spawn(shared.accept(stream, peer));
                    }
                    Err(error) => {
                        tracing::warn!(%error, "a connection to the proxy failed");
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                }
            }
        });
        Ok(Self {
            address,
            accept,
            shared,
        })
    }

    pub(super) fn address(&self) -> SocketAddr {
        self.address
    }

    pub(super) fn switches(&self) -> &Switches {
        &self.shared.switches
    }

    /// Known only after Windows was pointed at this proxy.
    pub(super) fn go_through(&self, upstream: Upstream) {
        let _ = self.shared.upstream.set(upstream);
    }

    /// Sends a request that the user wrote. It passes the rules like any other.
    pub(super) fn compose(
        &self,
        method: &str,
        url: &str,
        headers: Vec<Header>,
        body: Vec<u8>,
        note: &str,
    ) -> Result<u32, String> {
        let method = Method::from_bytes(method.as_bytes())
            .map_err(|_| format!("“{method}” is not a method"))?;
        let (target, _) = Target::parse(url)?;
        if self.shared.is_self(&target) {
            return Err("This address is the proxy itself".to_owned());
        }
        let mut headers = headers;
        header_map(&headers)?;
        remove_connection_headers(&mut headers, false);
        let client = Arc::new(Client {
            process: Some("RustRaven".to_owned()),
            secure: None,
            server: tokio::sync::Mutex::default(),
        });
        let shared = Arc::clone(&self.shared);
        let entry = shared.begin(&client, false, &method, url.to_owned());
        let id = entry.id().ok_or("The session is full")?;
        let message = Outgoing {
            method: method.to_string(),
            url: url.to_owned(),
            status: 0,
            headers,
            payload: Payload::Held(body.into()),
            changes: vec![note.to_owned()],
            effects: Vec::new(),
        };
        let tasks = Arc::clone(&self.shared);
        tasks.tasks.spawn(async move {
            let guard = Guard(Arc::clone(&entry));
            let response = shared.pass_on(client, entry, guard, message, None).await;
            // Reading it to the end records it.
            let _ = response.into_body().collect().await;
        });
        Ok(id)
    }

    pub(super) async fn stop(self) {
        self.accept.abort();
        let _ = self.accept.await;
        let mut tasks = std::mem::take(&mut *lock(&self.shared.tasks.0));
        tasks.shutdown().await;
    }
}

fn whole(body: impl Into<Bytes>) -> Body {
    Full::new(body.into())
        .map_err(|never| match never {})
        .boxed_unsync()
}

/// An answer of the proxy itself.
fn answer(status: StatusCode, text: &str) -> Response<Body> {
    let mut response = Response::new(whole(text.to_owned()));
    *response.status_mut() = status;
    let kind = HeaderValue::from_static("text/plain; charset=utf-8");
    response.headers_mut().insert(header::CONTENT_TYPE, kind);
    response
}

/// Header values are bytes. Each becomes one character, so that nothing is lost.
fn headers_of(map: &HeaderMap) -> Vec<Header> {
    map.iter()
        .map(|(name, value)| Header {
            name: name.to_string(),
            value: value.as_bytes().iter().map(|b| char::from(*b)).collect(),
        })
        .collect()
}

pub(super) fn header_map(headers: &[Header]) -> Result<HeaderMap, String> {
    let mut map = HeaderMap::new();
    for Header { name, value } in headers {
        let wrong = || format!("The header “{name}: {value}” is not valid");
        let bytes: Vec<u8> = value
            .chars()
            .map(|c| u8::try_from(u32::from(c)).map_err(|_| wrong()))
            .collect::<Result<_, _>>()?;
        map.append(
            HeaderName::from_bytes(name.as_bytes()).map_err(|_| wrong())?,
            HeaderValue::from_bytes(&bytes).map_err(|_| wrong())?,
        );
    }
    Ok(map)
}

/// A body that is held completely, or one that flows through.
enum Payload {
    Held(Bytes),
    Flowing(Body),
}

impl Payload {
    /// Waits for the whole body unless it is too large.
    async fn hold(self) -> Result<Self, BoxError> {
        let Self::Flowing(mut body) = self else {
            return Ok(self);
        };
        if body.size_hint().lower() > HELD_BODY as u64 {
            return Ok(Self::Flowing(body));
        }
        let mut data = Vec::new();
        while let Some(frame) = body.frame().await {
            if let Ok(part) = frame?.into_data() {
                data.extend_from_slice(&part);
            }
            if data.len() > HELD_BODY {
                let first = Some(Bytes::from(data));
                return Ok(Self::Flowing(Joined { first, rest: body }.boxed_unsync()));
            }
        }
        Ok(Self::Held(data.into()))
    }

    fn held(&self) -> Option<&Bytes> {
        match self {
            Self::Held(data) => Some(data),
            Self::Flowing(_) => None,
        }
    }

    fn text(&self, headers: &[Header]) -> Option<String> {
        let message = Message {
            headers: headers.to_vec(),
            ..Message::default()
        };
        let encoding = message.header("content-encoding").unwrap_or_default();
        let (data, complete) = unpack(self.held()?, encoding).ok()?;
        String::from_utf8(data).ok().filter(|_| complete)
    }
}

/// Continues a body whose beginning was already read.
struct Joined {
    first: Option<Bytes>,
    rest: Body,
}

impl HttpBody for Joined {
    type Data = Bytes;
    type Error = BoxError;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, BoxError>>> {
        match self.first.take() {
            Some(first) => Poll::Ready(Some(Ok(Frame::data(first)))),
            None => Pin::new(&mut self.rest).poll_frame(context),
        }
    }
}

/// Ends the exchange if nothing else did, such as when the program hangs up.
struct Guard(Arc<Entry>);

impl Drop for Guard {
    fn drop(&mut self) {
        self.0.finish(Some("The program closed the connection"));
    }
}

/// Notes a body while it flows through.
struct Recorded {
    body: Body,
    side: MessageKind,
    entry: Arc<Entry>,
    began: Instant,
    /// For a response, which ends the exchange.
    guard: Option<Guard>,
}

impl Recorded {
    fn end(&mut self, failure: Option<&str>) {
        if let Some(guard) = self.guard.take() {
            let receive = self.began.elapsed().as_micros() as u64;
            guard.0.update(|e| e.timing.receive = Some(receive));
            guard.0.finish(failure);
        }
    }
}

impl HttpBody for Recorded {
    type Data = Bytes;
    type Error = BoxError;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, BoxError>>> {
        let frame = ready!(Pin::new(&mut self.body).poll_frame(context));
        match &frame {
            Some(Ok(frame)) => {
                if let Some(data) = frame.data_ref() {
                    self.entry.capture(self.side, data);
                }
            }
            Some(Err(error)) => {
                let reason = format!("The transfer broke off: {error}");
                self.end(Some(&reason));
            }
            None => self.end(None),
        }
        Poll::Ready(frame)
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

impl Drop for Recorded {
    fn drop(&mut self) {
        // A body of known length is not asked for more once all of it was passed on.
        if self.body.is_end_stream() {
            self.end(None);
        }
    }
}

/// A request or response between receiving it and passing it on.
struct Outgoing {
    method: String,
    url: String,
    status: u16,
    headers: Vec<Header>,
    payload: Payload,
    changes: Vec<String>,
    effects: Vec<Effect>,
}

impl Outgoing {
    fn replace_body(&mut self, data: impl Into<Bytes>) {
        self.payload = Payload::Held(data.into());
        self.headers
            .retain(|h| !h.name.eq_ignore_ascii_case("content-encoding"));
    }

    fn edit(&mut self, edited: EditedMessage, stage: MessageKind) {
        let mut note = |text: &str, part, before: String, after: String| {
            if before != after {
                let effect = Effect::change(None, text, part, Some(before), Some(after));
                self.effects.push(effect);
            }
        };
        match stage {
            MessageKind::Request => {
                let before = format!("{} {}", self.method, self.url);
                let after = format!("{} {}", edited.method, edited.url);
                note("changed the address", ChangedPart::Address, before, after);
                self.method = edited.method;
                self.url = edited.url;
            }
            MessageKind::Response => {
                let status = edited.status.unwrap_or(self.status);
                let (before, after) = (self.status.to_string(), status.to_string());
                note("changed the status", ChangedPart::Status, before, after);
                self.status = status;
            }
        }
        for name in names_of(&self.headers, &edited.headers) {
            let part = ChangedPart::Header {
                message: stage,
                name: name.clone(),
            };
            let before = values_of(&self.headers, &name);
            let after = values_of(&edited.headers, &name);
            if before != after {
                let effect = Effect::change(None, "changed a header", part, before, after);
                self.effects.push(effect);
            }
        }
        self.headers = edited.headers;
        if let Some(body) = edited.body {
            let before = self.payload.text(&self.headers).map(|text| excerpt(&text));
            let part = ChangedPart::Body { message: stage };
            let after = Some(excerpt(&body));
            let effect = Effect::change(None, "changed the body", part, before, after);
            self.effects.push(effect);
            self.replace_body(body);
        }
    }

    /// Applies what changes the message itself.
    fn apply(&mut self, rule: &str, action: &HttpAction, stage: MessageKind) {
        let by = Some(rule);
        let header = |name: &str| ChangedPart::Header {
            message: stage,
            name: name.to_owned(),
        };
        let effect = match action {
            HttpAction::SetHeader { name, value, .. } => {
                let before = values_of(&self.headers, name);
                set_header(&mut self.headers, name, value);
                Effect::change(
                    by,
                    "set a header",
                    header(name),
                    before,
                    Some(value.clone()),
                )
            }
            HttpAction::RemoveHeader { name, .. } => {
                let Some(before) = values_of(&self.headers, name) else {
                    return;
                };
                self.headers.retain(|h| !h.name.eq_ignore_ascii_case(name));
                Effect::change(by, "removed a header", header(name), Some(before), None)
            }
            HttpAction::ReplaceUrl { find, replace } => {
                let changed = self.url.replace(find, replace);
                if changed == self.url {
                    return;
                }
                if Target::parse(&changed).is_err() {
                    let text = format!("could not change the address, {changed} is not valid");
                    Effect::note(rule, text)
                } else {
                    let before = std::mem::replace(&mut self.url, changed.clone());
                    let part = ChangedPart::Address;
                    Effect::change(by, "changed the address", part, Some(before), Some(changed))
                }
            }
            HttpAction::ReplaceBody { find, replace, .. } => {
                match self.payload.text(&self.headers) {
                    Some(text) if text.contains(find) => {
                        let places = text.matches(find).count();
                        self.replace_body(text.replace(find, replace));
                        let text = match places {
                            1 => "replaced text in the body".to_owned(),
                            _ => format!("replaced text in the body in {places} places"),
                        };
                        let (before, after) = (Some(excerpt(find)), Some(excerpt(replace)));
                        let part = ChangedPart::Body { message: stage };
                        Effect::change(by, &text, part, before, after)
                    }
                    Some(_) => return,
                    None => Effect::note(
                        rule,
                        "could not change the body, because it is not text or too large",
                    ),
                }
            }
            HttpAction::SetStatus { status } => {
                let before = std::mem::replace(&mut self.status, *status).to_string();
                let part = ChangedPart::Status;
                let after = Some(status.to_string());
                Effect::change(by, "set the status", part, Some(before), after)
            }
            _ => return,
        };
        self.effects.push(effect);
    }

    /// Shows the message as it is now in the list.
    fn show(&mut self, entry: &Entry, stage: MessageKind) {
        let parsed = Target::parse(&self.url).ok();
        entry.update(|exchange| {
            exchange.changes.append(&mut self.changes);
            exchange.effects.append(&mut self.effects);
            match stage {
                MessageKind::Request => {
                    self.method.clone_into(&mut exchange.method);
                    self.url.clone_into(&mut exchange.url);
                    self.headers.clone_into(&mut exchange.request.headers);
                    if let Some((target, uri)) = parsed {
                        exchange.host = target.host;
                        exchange.path = path_of(&uri);
                    }
                }
                MessageKind::Response => {
                    exchange.status = Some(self.status);
                    let response = exchange.response.get_or_insert_default();
                    self.headers.clone_into(&mut response.headers);
                }
            }
        });
        if let Some(data) = self.payload.held() {
            entry.reset_body(stage);
            entry.capture(stage, data);
        }
    }

    /// The headers and body to pass on. A held body is already recorded.
    fn finish(
        self,
        entry: &Arc<Entry>,
        side: MessageKind,
        guard: Option<Guard>,
    ) -> Result<(HeaderMap, Body), String> {
        let mut map = header_map(&self.headers)?;
        let body = match self.payload {
            Payload::Held(data) => {
                if !data.is_empty() || map.contains_key(header::CONTENT_LENGTH) {
                    map.insert(header::CONTENT_LENGTH, HeaderValue::from(data.len()));
                }
                if let Some(guard) = guard {
                    guard.0.finish(None);
                }
                whole(data)
            }
            Payload::Flowing(body) => Recorded {
                body,
                side,
                entry: Arc::clone(entry),
                began: Instant::now(),
                guard,
            }
            .boxed_unsync(),
        };
        Ok((map, body))
    }
}

fn path_of(uri: &Uri) -> String {
    let path = uri.path_and_query().map_or("/", |p| p.as_str());
    if path.is_empty() { "/" } else { path }.to_owned()
}

/// Removes what is only meant for the connection to the proxy.
fn remove_connection_headers(headers: &mut Vec<Header>, keep_length: bool) {
    let named: Vec<String> = headers
        .iter()
        .filter(|h| h.name.eq_ignore_ascii_case("connection"))
        .flat_map(|h| h.value.split(','))
        .map(|name| name.trim().to_ascii_lowercase())
        .collect();
    headers.retain(|h| {
        let name = h.name.to_ascii_lowercase();
        (keep_length && name == "content-length")
            || !(is_managed_header(&name) || named.contains(&name))
    });
}

/// How a request ended before a server was asked.
enum Verdict {
    Send,
    Answer(Response<Body>),
}

impl Shared {
    async fn accept(self: Arc<Self>, stream: TcpStream, peer: SocketAddr) {
        let _ = stream.set_nodelay(true);
        let port = self.port;
        let process = tokio::task::spawn_blocking(move || process_of(peer.port(), port))
            .await
            .unwrap_or_default();
        let client = Client {
            process,
            secure: None,
            server: tokio::sync::Mutex::default(),
        };
        self.serve(stream, Arc::new(client)).await;
    }

    async fn serve<S>(self: Arc<Self>, stream: S, client: Arc<Client>)
    where
        S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    {
        let service = service_fn(move |request| {
            let (shared, client) = (Arc::clone(&self), Arc::clone(&client));
            async move { Ok::<_, std::convert::Infallible>(shared.handle(client, request).await) }
        });
        let connection = hyper::server::conn::http1::Builder::new()
            .serve_connection(TokioIo::new(stream), service)
            .with_upgrades();
        if let Err(error) = connection.await {
            tracing::debug!(%error, "a connection to the proxy ended early");
        }
    }

    fn rules(&self) -> Arc<Vec<HttpRule>> {
        let rules = self.rules.read().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(&rules)
    }

    fn holds(&self, stage: MessageKind) -> bool {
        *lock(&self.switches.hold) == Some(stage)
    }

    /// A request to the proxy itself would go around in circles.
    fn is_self(&self, target: &Target) -> bool {
        let local = matches!(target.host.as_str(), "localhost" | "127.0.0.1" | "::1");
        local && target.port == self.port
    }

    fn decrypts(&self, host: &str, process: Option<&String>) -> Option<&Arc<Authority>> {
        let fits = |pattern: &str| glob(pattern, host);
        let excluded = |p: &String| p.strip_prefix('-').is_some_and(fits);
        let wanted = self.decrypt_hosts.iter().any(|p| fits(p));
        let excluded = self.decrypt_hosts.iter().any(excluded);
        let refused = lock(&self.refused).contains(&(process.cloned(), host.to_owned()));
        self.authority
            .as_ref()
            .filter(|_| wanted && !excluded && !refused)
    }

    fn begin(&self, client: &Client, tunnel: bool, method: &Method, url: String) -> Arc<Entry> {
        let parsed = Target::parse(&url).ok();
        self.session.add(Exchange {
            id: 0,
            started_at: Timestamp::now(),
            process: client.process.clone(),
            tunnel,
            method: method.to_string(),
            host: parsed
                .as_ref()
                .map(|(t, _)| t.host.clone())
                .unwrap_or_default(),
            path: parsed.map(|(_, uri)| path_of(&uri)).unwrap_or_default(),
            url,
            request: Message::default(),
            status: None,
            response: None,
            state: ExchangeState::Active,
            timing: Timing::default(),
            highlight: None,
            hidden: false,
            changes: Vec::new(),
            effects: Vec::new(),
        })
    }

    async fn handle(
        self: Arc<Self>,
        client: Arc<Client>,
        mut request: Request<Incoming>,
    ) -> Response<Body> {
        if request.method() == Method::CONNECT && client.secure.is_none() {
            return self.connect(client, request).await;
        }
        let url = match (&client.secure, request.uri().scheme_str()) {
            (Some((host, port)), None) => {
                let target = Target::new(true, host, Some(*port));
                format!("https://{}{}", target.authority(), path_of(request.uri()))
            }
            (None, Some("http")) => request.uri().to_string(),
            _ => {
                return answer(
                    StatusCode::BAD_REQUEST,
                    "This is the proxy of RustRaven. Enter it as proxy in a program, not as address.",
                );
            }
        };
        match Target::parse(&url) {
            Err(reason) => return answer(StatusCode::BAD_REQUEST, &reason),
            Ok((target, _)) if self.is_self(&target) => {
                return answer(
                    StatusCode::LOOP_DETECTED,
                    "This address is the proxy itself.",
                );
            }
            Ok(_) => {}
        }
        let entry = self.begin(&client, false, request.method(), url.clone());
        let guard = Guard(Arc::clone(&entry));
        let websocket = request
            .headers()
            .get(header::UPGRADE)
            .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"websocket"));
        let program = websocket.then(|| hyper::upgrade::on(&mut request));
        let (parts, body) = request.into_parts();
        let mut headers = headers_of(&parts.headers);
        remove_connection_headers(&mut headers, true);
        let message = Outgoing {
            method: parts.method.to_string(),
            url,
            status: 0,
            headers,
            payload: if body.is_end_stream() {
                Payload::Held(Bytes::new())
            } else {
                Payload::Flowing(body.map_err(Into::into).boxed_unsync())
            },
            changes: Vec::new(),
            effects: Vec::new(),
        };
        self.pass_on(client, entry, guard, message, program).await
    }

    /// Everything between receiving a request and answering it.
    async fn pass_on(
        self: Arc<Self>,
        client: Arc<Client>,
        entry: Arc<Entry>,
        guard: Guard,
        mut message: Outgoing,
        program: Option<hyper::upgrade::OnUpgrade>,
    ) -> Response<Body> {
        message.show(&entry, MessageKind::Request);
        match self.request_rules(&entry, &mut message).await {
            Ok(Verdict::Send) => {}
            Ok(Verdict::Answer(response)) => {
                entry.finish(None);
                return response;
            }
            Err(reason) => return refuse(&entry, &reason),
        }
        let response = match self.send(&client, &entry, message, program.is_some()).await {
            Ok(response) => response,
            Err(reason) => return refuse(&entry, &reason),
        };
        if response.status() == StatusCode::SWITCHING_PROTOCOLS {
            return self.switch(&entry, guard, program, response);
        }
        match self.respond(&entry, response, guard).await {
            Ok(response) => response,
            Err(reason) => refuse(&entry, &reason),
        }
    }

    /// Decides about a request before it is sent.
    async fn request_rules(
        &self,
        entry: &Arc<Entry>,
        message: &mut Outgoing,
    ) -> Result<Verdict, String> {
        let stage = MessageKind::Request;
        let rules = self.rules();
        let mut text = None;
        let exchange = entry.exchange();
        let facts = |body| Facts {
            exchange: &exchange,
            request_body: body,
            response_body: None,
        };
        if self.holds(stage) || needs_body(&rules, stage, &facts(None)) {
            message.hold(entry, stage).await?;
            text = message.payload.text(&message.headers);
        }
        // What cannot be read as text does not match, but is still decided.
        let body = message
            .payload
            .held()
            .map(|_| text.as_deref().unwrap_or(""));
        let mut hold = self.holds(stage);
        for (rule, action) in decide(&rules, stage, &facts(body)) {
            match action {
                HttpAction::Break { .. } => {
                    hold = true;
                    message.effects.push(Effect::note(rule, "held the request"));
                }
                HttpAction::Delay { milliseconds } => {
                    message
                        .effects
                        .push(Effect::note(rule, format!("waited {milliseconds} ms")));
                    tokio::time::sleep(Duration::from_millis(u64::from(*milliseconds))).await;
                }
                HttpAction::Block => {
                    message
                        .effects
                        .push(Effect::note(rule, "blocked the request"));
                    message.show(entry, stage);
                    let text = "Blocked by a rule in RustRaven.";
                    return Ok(Verdict::Answer(own_answer(entry, 403, "text/plain", text)));
                }
                HttpAction::Respond {
                    status,
                    content_type,
                    body,
                } => {
                    message
                        .effects
                        .push(Effect::note(rule, "answered instead of the server"));
                    message.show(entry, stage);
                    return Ok(Verdict::Answer(own_answer(
                        entry,
                        *status,
                        content_type,
                        body,
                    )));
                }
                action => mark_or_apply(entry, message, rule, action, stage),
            }
        }
        message.show(entry, stage);
        if hold {
            match entry.pause(ExchangeState::RequestPaused).await {
                BreakpointAnswer::Drop => return Err("Dropped at a breakpoint".to_owned()),
                BreakpointAnswer::Continue { edited } => {
                    if let Some(edited) = edited {
                        message.edit(edited, stage);
                        message.show(entry, stage);
                    }
                }
            }
        }
        Ok(Verdict::Send)
    }

    async fn respond(
        &self,
        entry: &Arc<Entry>,
        response: Response<Incoming>,
        guard: Guard,
    ) -> Result<Response<Body>, String> {
        let stage = MessageKind::Response;
        let (parts, body) = response.into_parts();
        let mut headers = headers_of(&parts.headers);
        remove_connection_headers(&mut headers, true);
        let mut message = Outgoing {
            method: String::new(),
            url: entry.exchange().url,
            status: parts.status.as_u16(),
            headers,
            payload: Payload::Flowing(body.map_err(Into::into).boxed_unsync()),
            changes: Vec::new(),
            effects: Vec::new(),
        };
        message.show(entry, stage);

        let rules = self.rules();
        let exchange = entry.exchange();
        let sent = self.holds(stage)
            || needs_body(
                &rules,
                stage,
                &Facts {
                    exchange: &exchange,
                    request_body: None,
                    response_body: None,
                },
            );
        let mut texts = (None, None);
        if sent {
            message.hold(entry, stage).await?;
            texts = (entry.request_text(), message.payload.text(&message.headers));
        }
        let held = message.payload.held().is_some();
        let facts = Facts {
            exchange: &exchange,
            request_body: sent.then(|| texts.0.as_deref().unwrap_or("")),
            response_body: held.then(|| texts.1.as_deref().unwrap_or("")),
        };
        let mut hold = self.holds(stage);
        for (rule, action) in decide(&rules, stage, &facts) {
            match action {
                HttpAction::Break { .. } => {
                    hold = true;
                    message
                        .effects
                        .push(Effect::note(rule, "held the response"));
                }
                action => mark_or_apply(entry, &mut message, rule, action, stage),
            }
        }
        message.show(entry, stage);
        if hold {
            match entry.pause(ExchangeState::ResponsePaused).await {
                BreakpointAnswer::Drop => return Err("Dropped at a breakpoint".to_owned()),
                BreakpointAnswer::Continue { edited } => {
                    if let Some(edited) = edited {
                        message.edit(edited, stage);
                        message.show(entry, stage);
                    }
                }
            }
        }
        let status = StatusCode::from_u16(message.status).map_err(|e| e.to_string())?;
        // An answer to HEAD, or one without content, says a length but has no body.
        let empty = exchange.method == "HEAD" || matches!(message.status, 204 | 304);
        if empty && matches!(message.payload, Payload::Held(_)) {
            message.payload = Payload::Flowing(whole(Bytes::new()));
        }
        let (headers, body) = message.finish(entry, stage, Some(guard))?;
        let mut response = Response::new(body);
        *response.status_mut() = status;
        *response.headers_mut() = headers;
        Ok(response)
    }

    /// Sends a request over the connection of this client, or a new one.
    async fn send(
        &self,
        client: &Client,
        entry: &Arc<Entry>,
        message: Outgoing,
        websocket: bool,
    ) -> Result<Response<Incoming>, String> {
        let (target, uri) = Target::parse(&message.url)?;
        if self.is_self(&target) {
            return Err("A rule sent the request to the proxy itself".to_owned());
        }
        let method = Method::from_bytes(message.method.as_bytes()).map_err(|e| e.to_string())?;
        let (mut headers, body) = message.finish(entry, MessageKind::Request, None)?;
        // The server has to be told the host that the address now names.
        if !headers.contains_key(header::HOST) || names_other_host(&target, &headers) {
            let host = HeaderValue::from_str(&target.authority()).map_err(|e| e.to_string())?;
            headers.insert(header::HOST, host);
        }
        if websocket {
            headers.insert(header::CONNECTION, HeaderValue::from_static("upgrade"));
            headers.insert(header::UPGRADE, HeaderValue::from_static("websocket"));
        }
        let mut request = Request::new(body);
        *request.method_mut() = method;
        let whole = !target.secure && self.through(&target).is_some();
        let address = if whole {
            uri.to_string()
        } else {
            path_of(&uri)
        };
        *request.uri_mut() = address.parse().map_err(|_| "The address is not valid")?;
        *request.headers_mut() = headers;

        let mut server = client.server.lock().await;
        let mut reused = match server.take() {
            Some((known, sender)) if known == target && !sender.is_closed() => Some(sender),
            _ => None,
        };
        if let Some(sender) = &mut reused
            && sender.ready().await.is_err()
        {
            reused = None;
        }
        let mut again = reused.is_some();
        let mut sender = match reused {
            Some(sender) => sender,
            None => self.open(&target, entry).await?,
        };
        loop {
            let sent = Instant::now();
            match sender.try_send_request(request).await {
                Ok(response) => {
                    let wait = sent.elapsed().as_micros() as u64;
                    entry.update(|e| e.timing.wait = Some(wait));
                    *server = Some((target, sender));
                    return Ok(response);
                }
                // The server closed an idle connection before anything was sent.
                Err(mut error) => match error.take_message() {
                    Some(unsent) if again => {
                        again = false;
                        request = unsent;
                        sender = self.open(&target, entry).await?;
                    }
                    _ => {
                        return Err(format!(
                            "{} did not answer: {}",
                            target.authority(),
                            reason(error.error())
                        ));
                    }
                },
            }
        }
    }

    fn through(&self, target: &Target) -> Option<&Target> {
        self.upstream.get()?.server(target)
    }

    /// Connects to a server, or to the proxy that leads to it.
    async fn dial(&self, target: &Target) -> Result<TcpStream, String> {
        let Some(proxy) = self.through(target) else {
            return dial(target).await;
        };
        let mut stream = dial(proxy).await?;
        if !target.secure {
            return Ok(stream);
        }
        let failed = |e: std::io::Error| format!("The proxy {} failed: {e}", proxy.authority());
        let name = format!("{}:{}", target.bracketed(), target.port);
        let request = format!("CONNECT {name} HTTP/1.1\r\nHost: {name}\r\n\r\n");
        stream.write_all(request.as_bytes()).await.map_err(failed)?;
        let mut answer = Vec::new();
        while !answer.ends_with(b"\r\n\r\n") && answer.len() < 16 * 1024 {
            answer.push(stream.read_u8().await.map_err(failed)?);
        }
        let first = String::from_utf8_lossy(&answer);
        let first = first.lines().next().unwrap_or_default();
        if first.split(' ').nth(1) == Some("200") {
            Ok(stream)
        } else {
            Err(format!("The proxy {} refused: {first}", proxy.authority()))
        }
    }

    async fn open(&self, target: &Target, entry: &Entry) -> Result<SendRequest<Body>, String> {
        let name = target.authority();
        let began = Instant::now();
        let stream = self.dial(target).await?;
        let connect = began.elapsed().as_micros() as u64;
        entry.update(|e| e.timing.connect = Some(connect));
        if !target.secure {
            return self.greet(stream, &name).await;
        }
        let server = ServerName::try_from(target.host.clone())
            .map_err(|_| format!("{} is not a valid host", target.host))?;
        let began = Instant::now();
        let stream = timeout(CONNECT_TIME, self.tls.connect(server, stream))
            .await
            .map_err(|_| format!("{name} did not finish the encrypted greeting"))?
            .map_err(|error| {
                format!("The connection to {name} is not safe, so it was not made: {error}")
            })?;
        let tls = began.elapsed().as_micros() as u64;
        entry.update(|e| e.timing.tls = Some(tls));
        self.greet(stream, &name).await
    }

    async fn greet<S>(&self, stream: S, name: &str) -> Result<SendRequest<Body>, String>
    where
        S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    {
        let (sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .map_err(|error| format!("{name} did not answer: {error}"))?;
        self.tasks.spawn(async move {
            let _ = connection.with_upgrades().await;
        });
        Ok(sender)
    }

    /// A WebSocket: what follows is passed on, and only its size is noted.
    fn switch(
        &self,
        entry: &Arc<Entry>,
        guard: Guard,
        program: Option<hyper::upgrade::OnUpgrade>,
        mut response: Response<Incoming>,
    ) -> Response<Body> {
        let server = hyper::upgrade::on(&mut response);
        let Some(program) = program else {
            return refuse(entry, "The server changed the protocol without being asked");
        };
        let headers = headers_of(response.headers());
        entry.update(|e| {
            e.status = Some(101);
            e.response = Some(Message {
                headers,
                ..Message::default()
            });
            e.changes
                .push("Became a WebSocket. Its messages are not shown".to_owned());
        });
        let entry = Arc::clone(entry);
        self.tasks.spawn(async move {
            let _guard = guard;
            if let (Ok(program), Ok(server)) = (program.await, server.await) {
                pass(TokioIo::new(program), TokioIo::new(server), &entry).await;
            }
        });
        let mut answer = Response::new(whole(Bytes::new()));
        *answer.status_mut() = response.status();
        *answer.headers_mut() = response.headers().clone();
        answer
    }

    /// `CONNECT`: opens an encrypted connection, which is decrypted only if asked for.
    async fn connect(
        self: Arc<Self>,
        client: Arc<Client>,
        mut request: Request<Incoming>,
    ) -> Response<Body> {
        let Some(target) = request
            .uri()
            .authority()
            .map(|a| Target::new(true, a.host(), a.port_u16()))
            .filter(|t| !t.host.is_empty())
        else {
            return answer(StatusCode::BAD_REQUEST, "The host is missing.");
        };
        if self.is_self(&target) {
            return answer(
                StatusCode::LOOP_DETECTED,
                "This address is the proxy itself.",
            );
        }
        if let Some(authority) = self.decrypts(&target.host, client.process.as_ref()) {
            let config = authority.server(&target.host);
            let program = hyper::upgrade::on(&mut request);
            let shared = Arc::clone(&self);
            self.tasks.spawn(async move {
                let Ok(program) = program.await else { return };
                shared
                    .decrypt(client, target, config, TokioIo::new(program))
                    .await;
            });
            return Response::new(whole(Bytes::new()));
        }

        let url = format!("https://{}/", target.authority());
        let entry = self.begin(&client, true, request.method(), url);
        let guard = Guard(Arc::clone(&entry));
        // An unread connection can be marked, delayed or blocked, but not changed.
        let rules = self.rules();
        let exchange = entry.exchange();
        let facts = Facts {
            exchange: &exchange,
            request_body: None,
            response_body: None,
        };
        for (rule, action) in decide(&rules, MessageKind::Request, &facts) {
            match action {
                HttpAction::Highlight { .. } | HttpAction::Hide => {
                    let effect = mark(&entry, rule, action);
                    entry.update(|e| e.effects.extend(effect));
                }
                HttpAction::Delay { milliseconds } => {
                    let text = format!("waited {milliseconds} ms");
                    entry.update(|e| e.effects.push(Effect::note(rule, text)));
                    tokio::time::sleep(Duration::from_millis(u64::from(*milliseconds))).await;
                }
                HttpAction::Block => {
                    entry.update(|e| e.effects.push(Effect::note(rule, "blocked the connection")));
                    let text = "Blocked by a rule in RustRaven.";
                    let response = own_answer(&entry, 403, "text/plain", text);
                    entry.finish(None);
                    return response;
                }
                _ => {}
            }
        }
        let began = Instant::now();
        let mut server = match self.dial(&target).await {
            Ok(server) => server,
            Err(reason) => return refuse(&entry, &reason),
        };
        let connect = began.elapsed().as_micros() as u64;
        entry.update(|e| {
            e.timing.connect = Some(connect);
            e.status = Some(200);
            e.response = Some(Message::default());
        });
        let program = hyper::upgrade::on(&mut request);
        self.tasks.spawn(async move {
            let _guard = guard;
            if let Ok(program) = program.await {
                pass(TokioIo::new(program), &mut server, &entry).await;
            }
        });
        Response::new(whole(Bytes::new()))
    }

    /// Boxed, because the decrypted requests are handled by the same code again.
    fn decrypt(
        self: Arc<Self>,
        client: Arc<Client>,
        target: Target,
        config: Result<Arc<rustls::ServerConfig>, TrafficError>,
        program: TokioIo<hyper::upgrade::Upgraded>,
    ) -> Pin<Box<dyn Future<Output = ()> + Send>> {
        Box::pin(async move {
            let accepted = match config {
                Ok(config) => TlsAcceptor::from(config)
                    .accept(program)
                    .await
                    .map_err(|error| {
                        format!(
                            "{} did not accept the certificate of RustRaven: {error}. Its connections to \
                         this host now pass unread. To read them, let it trust the certificate",
                            client.process.as_deref().unwrap_or("The program")
                        )
                    }),
                Err(error) => Err(error.to_string()),
            };
            match accepted {
                Ok(stream) => {
                    let inner = Client {
                        process: client.process.clone(),
                        secure: Some((target.host, target.port)),
                        server: tokio::sync::Mutex::default(),
                    };
                    self.serve(stream, Arc::new(inner)).await;
                }
                Err(reason) => {
                    let refused = (client.process.clone(), target.host.clone());
                    lock(&self.refused).insert(refused);
                    let url = format!("https://{}/", target.authority());
                    let entry = self.begin(&client, true, &Method::CONNECT, url);
                    entry.finish(Some(&reason));
                }
            }
        })
    }
}

/// Whether a rule or the user sent the request to another host than the program meant.
fn names_other_host(target: &Target, headers: &HeaderMap) -> bool {
    let named = headers.get(header::HOST).and_then(|h| h.to_str().ok());
    let named = named
        .and_then(|h| h.parse::<hyper::http::uri::Authority>().ok())
        .map(|a| Target::new(target.secure, a.host(), a.port_u16()));
    named.is_some_and(|named| named != *target)
}

impl Outgoing {
    async fn hold(&mut self, entry: &Entry, stage: MessageKind) -> Result<(), String> {
        let payload = std::mem::replace(&mut self.payload, Payload::Held(Bytes::new()));
        self.payload = payload
            .hold()
            .await
            .map_err(|error| format!("The transfer broke off: {error}"))?;
        self.show(entry, stage);
        Ok(())
    }
}

impl Entry {
    fn request_text(&self) -> Option<String> {
        let exchange = self.exchange();
        let data = self.request_body();
        Payload::Held(data.into()).text(&exchange.request.headers)
    }
}

/// The innermost reason, which says more than "connection error".
fn reason(error: &dyn std::error::Error) -> String {
    let mut error = error;
    while let Some(source) = error.source() {
        error = source;
    }
    error.to_string()
}

async fn dial(target: &Target) -> Result<TcpStream, String> {
    let name = target.authority();
    let stream = timeout(
        CONNECT_TIME,
        TcpStream::connect((target.host.as_str(), target.port)),
    )
    .await
    .map_err(|_| format!("{name} did not answer in time"))?
    .map_err(|error| format!("{name} cannot be reached: {error}"))?;
    let _ = stream.set_nodelay(true);
    Ok(stream)
}

/// Passes data on in both directions and notes how much it was.
async fn pass<A, B>(mut program: A, mut server: B, entry: &Arc<Entry>)
where
    A: AsyncRead + AsyncWrite + Unpin,
    B: AsyncRead + AsyncWrite + Unpin,
{
    let (up, down, failure) = match copy_bidirectional(&mut program, &mut server).await {
        Ok((up, down)) => (up, down, None),
        // Many programs end encrypted connections without a goodbye.
        Err(error) => (0, 0, Some(error)),
    };
    entry.update(|e| {
        e.request.body_bytes = up;
        if let Some(response) = &mut e.response {
            response.body_bytes = down;
        }
        if let Some(error) = failure {
            e.changes.push(format!("Ended early: {error}"));
        }
    });
    entry.finish(None);
}

/// Highlights or hides it in the list. Returns what was done.
fn mark(entry: &Entry, rule: &str, action: &HttpAction) -> Option<Effect> {
    let text = match action {
        HttpAction::Highlight { color } => {
            entry.update(|e| e.highlight = Some(*color));
            "highlighted it"
        }
        HttpAction::Hide => {
            entry.update(|e| e.hidden = true);
            "hid it in the list"
        }
        _ => return None,
    };
    Some(Effect::note(rule, text))
}

fn mark_or_apply(
    entry: &Entry,
    message: &mut Outgoing,
    rule: &str,
    action: &HttpAction,
    stage: MessageKind,
) {
    match action {
        HttpAction::Highlight { .. } | HttpAction::Hide => {
            message.effects.extend(mark(entry, rule, action));
        }
        action => message.apply(rule, action, stage),
    }
}

/// An answer that a rule gives in place of the server.
fn own_answer(entry: &Entry, status: u16, kind: &str, body: &str) -> Response<Body> {
    let headers = vec![Header {
        name: "content-type".to_owned(),
        value: kind.to_owned(),
    }];
    entry.update(|exchange| {
        exchange.status = Some(status);
        exchange.response = Some(Message {
            headers: headers.clone(),
            ..Message::default()
        });
    });
    entry.capture(MessageKind::Response, body.as_bytes());
    let mut response = Response::new(whole(body.to_owned()));
    *response.status_mut() = StatusCode::from_u16(status).unwrap_or(StatusCode::OK);
    *response.headers_mut() = header_map(&headers).unwrap_or_default();
    response
}

/// Tells the program that there is no answer, and why.
fn refuse(entry: &Arc<Entry>, reason: &str) -> Response<Body> {
    entry.finish(Some(reason));
    answer(StatusCode::BAD_GATEWAY, &format!("RustRaven: {reason}"))
}

/// Long texts are not repeated completely in the list of changes.
fn excerpt(text: &str) -> String {
    const SHOWN: usize = 2_000;
    match text.char_indices().nth(SHOWN) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

/// All values of a header, or `None` if it is not there.
fn values_of(headers: &[Header], name: &str) -> Option<String> {
    let values: Vec<_> = headers
        .iter()
        .filter(|h| h.name.eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str())
        .collect();
    (!values.is_empty()).then(|| values.join(", "))
}

/// The names in either list, each once.
fn names_of(before: &[Header], after: &[Header]) -> Vec<String> {
    let mut names: Vec<_> = before
        .iter()
        .chain(after)
        .map(|h| h.name.to_ascii_lowercase())
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Which program holds the other end of a connection to the proxy.
fn process_of(client_port: u16, proxy_port: u16) -> Option<String> {
    let connections = rustraven_platform::connections().ok()?;
    let connection = connections.into_iter().find(|c| {
        c.local.port == client_port && c.remote.as_ref().is_some_and(|r| r.port == proxy_port)
    })?;
    let origin = rustraven_platform::process_origin(connection.pid)?;
    Some(format!("{} ({})", origin.name, connection.pid))
}
