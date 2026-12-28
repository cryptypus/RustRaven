//! The whole proxy between a real client and a real server on this computer.
#![allow(clippy::unwrap_used)]

use std::{convert::Infallible, io::Write, net::SocketAddr, time::Duration};

use http_body_util::{BodyExt, Full};
use hyper::{Request, Response, body::Bytes, body::Incoming, header, service::service_fn};
use hyper_util::rt::TokioIo;
use rustls::pki_types::{CertificateDer, ServerName};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

use super::{
    super::{
        BodyContent, HttpAction, HttpField, HttpOperator,
        authority::provider,
        proxy::Upstream,
        rules::tests::{rule, when},
    },
    *,
};

const BIG: usize = 40 * 1024 * 1024;

/// Answers with what it received, or something special for some paths.
async fn origin(request: Request<Incoming>) -> Result<Response<Full<Bytes>>, Infallible> {
    let path = request.uri().path().to_owned();
    if path == "/socket" {
        let mut request = request;
        let upgrade = hyper::upgrade::on(&mut request);
        tokio::spawn(async move {
            let mut stream = TokioIo::new(upgrade.await.unwrap());
            let mut data = [0; 5];
            stream.read_exact(&mut data).await.unwrap();
            data.reverse();
            stream.write_all(&data).await.unwrap();
        });
        let response = Response::builder()
            .status(101)
            .header(header::CONNECTION, "upgrade")
            .header(header::UPGRADE, "websocket")
            .body(Full::default());
        return Ok(response.unwrap());
    }
    let mut seen = format!("{} {}\n", request.method(), request.uri());
    for (name, value) in request.headers() {
        seen += &format!("{name}: {}\n", value.to_str().unwrap_or("?"));
    }
    let body = request.into_body().collect().await.unwrap().to_bytes();
    seen += &String::from_utf8_lossy(&body);
    let response = Response::builder();
    Ok(match path.as_str() {
        "/missing" => response.status(404).body("not here".into()),
        "/big" => response.body(vec![b'x'; BIG].into()),
        "/packed" => {
            let mut encoder =
                flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            encoder.write_all(b"hello world").unwrap();
            response
                .header(header::CONTENT_ENCODING, "gzip")
                .body(encoder.finish().unwrap().into())
        }
        _ => response
            .header("x-origin", "yes")
            .header(header::CONTENT_TYPE, "text/plain")
            .body(seen.into()),
    }
    .unwrap())
}

async fn serve(stream: impl AsyncRead + AsyncWrite + Unpin + Send + 'static) {
    let _ = hyper::server::conn::http1::Builder::new()
        .serve_connection(TokioIo::new(stream), service_fn(origin))
        .with_upgrades()
        .await;
}

/// A web server, encrypted with a certificate from `authority` if there is one.
async fn start_origin(authority: Option<Arc<Authority>>) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            match &authority {
                None => drop(tokio::spawn(serve(stream))),
                Some(authority) => {
                    let config = authority.server("localhost").unwrap();
                    tokio::spawn(async move {
                        let acceptor = tokio_rustls::TlsAcceptor::from(config);
                        if let Ok(stream) = acceptor.accept(stream).await {
                            serve(stream).await;
                        }
                    });
                }
            }
        }
    });
    address
}

fn trusting(authority: Option<&[u8]>) -> rustls::ClientConfig {
    let mut roots = rustls::RootCertStore::empty();
    if let Some(certificate) = authority {
        roots
            .add(CertificateDer::from(certificate.to_vec()))
            .unwrap();
    }
    rustls::ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth()
}

fn settings(decrypt_hosts: Vec<String>) -> HttpSettings {
    HttpSettings {
        port: 0,
        windows_proxy: false,
        decrypt_hosts,
    }
}

struct Setup {
    folder: tempfile::TempDir,
    inspector: Arc<HttpInspector>,
}

impl Setup {
    async fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let database = Database::open(folder.path().join("test.db")).await.unwrap();
        let place = folder.path().join("inspection");
        let inspector = HttpInspector::new(database, place).await.unwrap();
        Self {
            folder,
            inspector: Arc::new(inspector),
        }
    }

    /// Any free port, and only servers of `trusted`.
    async fn start(&self, hosts: &[&str], trusted: Option<&[u8]>) -> (i64, String) {
        let hosts = hosts.iter().map(|h| (*h).to_owned()).collect();
        self.inspector
            .start_with(settings(hosts), trusting(trusted))
            .await
            .unwrap();
        let running = self.inspector.status().await.unwrap().running.unwrap();
        (running.session, running.address)
    }

    async fn rules(&self, rules: Vec<HttpRule>) {
        self.inspector.save_rules(rules).await.unwrap();
    }

    async fn all(&self, session: i64, filter: &str) -> Vec<Exchange> {
        let page = self.inspector.list(session, filter, 0).await.unwrap();
        page.exchanges
    }

    /// Waits for the background to note the end of an exchange.
    async fn wait(&self, session: i64, filter: &str) -> Exchange {
        for _ in 0..500 {
            if let Some(found) = self.all(session, filter).await.pop() {
                return found;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!(
            "nothing matches {filter}: {:#?}",
            self.all(session, "").await
        );
    }
}

/// Sends one request and reads everything until the connection ends.
async fn exchange(mut stream: impl AsyncRead + AsyncWrite + Unpin, request: &str) -> String {
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = Vec::new();
    let _ = stream.read_to_end(&mut answer).await;
    String::from_utf8_lossy(&answer).into_owned()
}

async fn ask(proxy: &str, request: &str) -> String {
    exchange(TcpStream::connect(proxy).await.unwrap(), request).await
}

fn get(origin: SocketAddr, path: &str) -> String {
    format!("GET http://{origin}{path} HTTP/1.1\r\nHost: {origin}\r\nConnection: close\r\n\r\n")
}

/// Opens an encrypted connection through the proxy.
async fn tunnel(proxy: &str, origin: SocketAddr) -> TcpStream {
    let mut stream = TcpStream::connect(proxy).await.unwrap();
    let connect = format!("CONNECT localhost:{} HTTP/1.1\r\n\r\n", origin.port());
    stream.write_all(connect.as_bytes()).await.unwrap();
    let mut answer = Vec::new();
    while !answer.ends_with(b"\r\n\r\n") {
        answer.push(stream.read_u8().await.unwrap());
    }
    assert!(answer.starts_with(b"HTTP/1.1 200"));
    stream
}

async fn encrypted(
    stream: TcpStream,
    trusted: &[u8],
) -> std::io::Result<tokio_rustls::client::TlsStream<TcpStream>> {
    let connector = tokio_rustls::TlsConnector::from(Arc::new(trusting(Some(trusted))));
    let name = ServerName::try_from("localhost").unwrap();
    connector.connect(name, stream).await
}

fn text(body: &BodyView) -> &str {
    match &body.content {
        BodyContent::Text { text } => text,
        other => panic!("{other:?}"),
    }
}

const REPLACE: fn(MessageKind, &str, &str) -> HttpAction =
    |message, find, replace| HttpAction::ReplaceBody {
        message,
        find: find.into(),
        replace: replace.into(),
    };

#[tokio::test]
async fn a_request_reaches_the_server_without_proxy_headers() {
    let origin = start_origin(None).await;
    let setup = Setup::new().await;
    let (session, proxy) = setup.start(&[], None).await;
    let request = format!(
        "POST http://{origin}/echo?q=a%20b HTTP/1.1\r\nHost: {origin}\r\nX-Hop: 1\r\n\
         Connection: close, X-Hop\r\nProxy-Connection: close\r\nContent-Length: 4\r\n\r\nsent"
    );
    let answer = ask(&proxy, &request).await;
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert!(answer.contains("POST /echo?q=a%20b\n") && answer.ends_with("sent"));
    assert!(!answer.contains("x-hop") && !answer.contains("proxy-connection"));

    assert_eq!(setup.wait(session, "status:200").await.method, "POST");
}

#[tokio::test]
async fn a_stopped_session_can_be_opened_again() {
    let origin = start_origin(None).await;
    let setup = Setup::new().await;
    let (session, proxy) = setup.start(&[], None).await;
    let request = format!(
        "POST http://{origin}/echo?q=a%20b HTTP/1.1\r\nHost: {origin}\r\nConnection: close\r\n\
         Content-Length: 4\r\n\r\nsent"
    );
    ask(&proxy, &request).await;
    ask(&proxy, &get(origin, "/missing")).await;
    setup.inspector.stop().await.unwrap();
    assert!(TcpStream::connect(&proxy).await.is_err());

    // As after a restart.
    *lock(&setup.inspector.opened) = None;
    let sessions = setup.inspector.sessions().await.unwrap();
    assert_eq!((sessions[0].id, sessions[0].exchanges), (session, 2));
    let posts = setup
        .all(session, "method:post status:200 header:x-origin")
        .await;
    let [found] = posts.as_slice() else {
        panic!("{posts:?}")
    };
    assert_eq!(found.state, ExchangeState::Done);
    assert!(found.timing.connect.is_some() && found.timing.tls.is_none());
    assert!(found.timing.total >= found.timing.wait);
    assert!(
        found
            .process
            .as_ref()
            .unwrap()
            .contains("rustraven_traffic")
    );
    let detail = setup.inspector.get(session, found.id).await.unwrap();
    assert_eq!(detail.query[0].value, "a b");
    assert_eq!(text(&detail.request_body), "sent");
    assert!(text(&detail.response_body).ends_with("sent"));

    let path = setup
        .inspector
        .export(session, "", None, setup.folder.path())
        .await;
    let har: serde_json::Value =
        serde_json::from_slice(&std::fs::read(path.unwrap()).unwrap()).unwrap();
    let entries = har["log"]["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["request"]["postData"]["text"], "sent");
    assert_eq!(entries[1]["response"]["status"], 404);

    setup.inspector.delete(session).await.unwrap();
    assert!(setup.inspector.list(session, "", 0).await.is_err());
}

#[tokio::test]
async fn rules_mark_change_and_answer() {
    let origin = start_origin(None).await;
    let setup = Setup::new().await;
    let path = |p: &str| vec![when(HttpField::Path, HttpOperator::Equals, p)];
    let request = MessageKind::Request;
    let response = MessageKind::Response;
    setup
        .rules(vec![
            rule(
                path("/echo"),
                vec![
                    HttpAction::SetHeader {
                        message: request,
                        name: "X-Added".into(),
                        value: "by rule".into(),
                    },
                    REPLACE(request, "secret", "public"),
                    HttpAction::RemoveHeader {
                        message: response,
                        name: "x-origin".into(),
                    },
                ],
            ),
            rule(path("/packed"), vec![REPLACE(response, "world", "there")]),
            rule(path("/blocked"), vec![HttpAction::Block]),
            rule(
                path("/own"),
                vec![HttpAction::Respond {
                    status: 201,
                    content_type: "application/json".into(),
                    body: "{}".into(),
                }],
            ),
            rule(
                path("/moved"),
                vec![HttpAction::ReplaceUrl {
                    find: "/moved".into(),
                    replace: "/packed".into(),
                }],
            ),
            rule(
                vec![when(HttpField::Status, HttpOperator::Equals, "404")],
                vec![
                    HttpAction::Highlight {
                        color: super::super::Highlight::Red,
                    },
                    HttpAction::SetStatus { status: 410 },
                ],
            ),
            rule(
                vec![when(
                    HttpField::ResponseBody,
                    HttpOperator::Contains,
                    "hello",
                )],
                vec![HttpAction::Hide],
            ),
        ])
        .await;
    let (session, proxy) = setup.start(&[], None).await;

    let body = "a secret";
    let answer = ask(
        &proxy,
        &format!(
            "POST http://{origin}/echo HTTP/1.1\r\nHost: {origin}\r\nConnection: close\r\n\
             Content-Length: {}\r\n\r\n{body}",
            body.len()
        ),
    )
    .await;
    assert!(answer.contains("x-added: by rule") && answer.ends_with("a public"));
    assert!(!answer.contains("x-origin"), "{answer}");

    let answer = ask(&proxy, &get(origin, "/packed")).await;
    assert!(answer.ends_with("\r\n\r\nhello there"), "{answer}");
    assert!(answer.contains("content-length: 11") && !answer.contains("content-encoding"));
    let answer = ask(&proxy, &get(origin, "/moved")).await;
    assert!(answer.ends_with("hello there"), "{answer}");
    assert!(
        ask(&proxy, &get(origin, "/blocked"))
            .await
            .starts_with("HTTP/1.1 403")
    );
    let answer = ask(&proxy, &get(origin, "/own")).await;
    assert!(answer.starts_with("HTTP/1.1 201") && answer.ends_with("{}"));
    assert!(
        ask(&proxy, &get(origin, "/missing"))
            .await
            .starts_with("HTTP/1.1 410")
    );

    setup.inspector.stop().await.unwrap();
    let marked = setup.all(session, "is:highlighted").await;
    assert_eq!((marked.len(), marked[0].path.as_str()), (1, "/missing"));
    assert_eq!(
        setup.all(session, "is:hidden").await.len(),
        2,
        "both have “hello”"
    );
    let changed = setup.all(session, "url:/packed is:changed").await;
    let effect = &changed[0].effects[0];
    assert_eq!(effect.rule.as_deref(), Some("Test"));
    let values = (effect.before.as_deref(), effect.after.as_deref());
    assert_eq!(values, (Some("world"), Some("there")));
    let marked = setup.all(session, "rule:test path").await.len();
    assert_eq!(marked, 0, "both parts have to hold");
    let effects = &setup.all(session, "url:/missing rule:test").await[0].effects;
    let texts: Vec<_> = effects.iter().map(|e| e.text.as_str()).collect();
    assert_eq!(texts, ["highlighted it", "set the status"]);

    // Rules are still there for the next start.
    let database = setup.inspector.database.clone();
    let again = HttpInspector::new(database, setup.folder.path().join("inspection"));
    assert_eq!(again.await.unwrap().rules().len(), 7);
}

#[tokio::test]
async fn a_breakpoint_holds_both_messages_until_the_user_decides() {
    let origin = start_origin(None).await;
    let setup = Setup::new().await;
    let hold = |message| HttpAction::Break { message };
    setup
        .rules(vec![rule(
            vec![],
            vec![hold(MessageKind::Request), hold(MessageKind::Response)],
        )])
        .await;
    let (session, proxy) = setup.start(&[], None).await;
    let request = get(origin, "/echo");
    let asked = tokio::spawn({
        let proxy = proxy.clone();
        async move { ask(&proxy, &request).await }
    });

    let held = setup.wait(session, "is:paused").await;
    assert_eq!(held.state, ExchangeState::RequestPaused);
    let mut edited = EditedMessage {
        method: "PUT".into(),
        url: "not an address".into(),
        status: None,
        headers: held.request.headers.clone(),
        body: Some("by hand".into()),
    };
    let answer = |edited: &EditedMessage| BreakpointAnswer::Continue {
        edited: Some(edited.clone()),
    };
    let refused = setup.inspector.answer(held.id, answer(&edited)).await;
    assert!(refused.is_err(), "a mistake must not end the breakpoint");
    edited.url = format!("http://{origin}/edited");
    setup
        .inspector
        .answer(held.id, answer(&edited))
        .await
        .unwrap();

    let held = loop {
        let held = setup.wait(session, "is:paused").await;
        if held.state == ExchangeState::ResponsePaused {
            break held;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    let detail = setup.inspector.get(session, held.id).await.unwrap();
    assert!(text(&detail.response_body).starts_with("PUT /edited"));
    let edited = EditedMessage {
        method: String::new(),
        url: String::new(),
        status: Some(202),
        headers: held.response.unwrap().headers,
        body: Some("changed answer".into()),
    };
    setup
        .inspector
        .answer(held.id, answer(&edited))
        .await
        .unwrap();
    let got = asked.await.unwrap();
    assert!(
        got.starts_with("HTTP/1.1 202") && got.ends_with("changed answer"),
        "{got}"
    );

    // Dropped, and given up by the program.
    let request = get(origin, "/echo");
    let asked = tokio::spawn({
        let proxy = proxy.clone();
        async move { ask(&proxy, &request).await }
    });
    let held = setup.wait(session, "is:paused").await;
    let dropped = setup
        .inspector
        .answer(held.id, BreakpointAnswer::Drop)
        .await;
    dropped.unwrap();
    assert!(asked.await.unwrap().starts_with("HTTP/1.1 502"));
    let mut stream = TcpStream::connect(&proxy).await.unwrap();
    stream
        .write_all(get(origin, "/echo").as_bytes())
        .await
        .unwrap();
    let held = setup.wait(session, "is:paused").await;
    drop(stream);
    let left = setup.wait(session, "is:failed closed").await;
    drop(left);
    assert!(
        setup
            .inspector
            .answer(held.id, BreakpointAnswer::Drop)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn https_is_passed_on_unread_unless_the_host_was_chosen() {
    let folder = tempfile::tempdir().unwrap();
    let real = Arc::new(Place::new(folder.path().to_owned()).create().unwrap());
    let origin = start_origin(Some(Arc::clone(&real))).await;
    let setup = Setup::new().await;
    let request = "GET /echo HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n";

    // The program sees the real certificate.
    let (session, proxy) = setup.start(&[], Some(real.certificate())).await;
    let stream = tunnel(&proxy, origin).await;
    let stream = encrypted(stream, real.certificate()).await.unwrap();
    assert!(exchange(stream, request).await.contains("GET /echo"));
    let seen = setup.wait(session, "is:tunnel size:>0").await;
    assert_eq!((seen.host.as_str(), seen.path.as_str()), ("localhost", "/"));
    assert!(seen.request.headers.is_empty() && seen.request.body_bytes > 0);
    setup.inspector.stop().await.unwrap();

    // Decrypting needs a certificate and a choice of hosts.
    let hosts = || vec!["localhost".to_owned()];
    assert!(setup.inspector.start(settings(hosts())).await.is_err());
    setup.inspector.create_authority().await.unwrap();
    let own = setup.inspector.certificate().unwrap();
    let (session, proxy) = setup.start(&["localhost"], Some(real.certificate())).await;
    let stream = tunnel(&proxy, origin).await;
    let stream = encrypted(stream, &own).await.unwrap();
    assert!(exchange(stream, request).await.contains("GET /echo"));
    let seen = setup.wait(session, "url:/echo status:200").await;
    assert_eq!(
        seen.url,
        format!("https://localhost:{}/echo", origin.port())
    );
    assert!(seen.timing.tls.is_some() && !seen.tunnel);

    // A program that does not trust it gets no connection, and the user learns why.
    // From then on it is left alone.
    let stream = tunnel(&proxy, origin).await;
    assert!(encrypted(stream, real.certificate()).await.is_err());
    let failed = setup.wait(session, "is:failed").await;
    let ExchangeState::Failed { reason } = failed.state else {
        panic!()
    };
    assert!(
        reason.contains("did not accept the certificate"),
        "{reason}"
    );
    let stream = tunnel(&proxy, origin).await;
    let stream = encrypted(stream, real.certificate()).await.unwrap();
    assert!(exchange(stream, request).await.contains("GET /echo"));
    assert!(setup.inspector.remove_authority().await.is_err());
    setup.inspector.stop().await.unwrap();
}

#[tokio::test]
async fn a_server_with_a_bad_certificate_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let real = Arc::new(Place::new(folder.path().to_owned()).create().unwrap());
    let origin = start_origin(Some(real)).await;
    let setup = Setup::new().await;
    setup.inspector.create_authority().await.unwrap();
    let own = setup.inspector.certificate().unwrap();
    // Checked by Windows, as in the real program.
    let hosts = vec!["*".to_owned()];
    setup.inspector.start(settings(hosts)).await.unwrap();
    let running = setup.inspector.status().await.unwrap().running.unwrap();
    let stream = tunnel(&running.address, origin).await;
    let stream = encrypted(stream, &own).await.unwrap();
    let answer = exchange(stream, "GET / HTTP/1.1\r\nHost: localhost\r\n\r\n");
    let answer = tokio::time::timeout(Duration::from_secs(3), answer).await;
    drop(answer);
    let failed = setup.wait(running.session, "is:failed").await;
    let ExchangeState::Failed { reason } = failed.state else {
        panic!()
    };
    assert!(reason.contains("is not safe"), "{reason}");
}

#[tokio::test]
async fn large_bodies_flow_through_completely_and_are_kept_in_part() {
    let origin = start_origin(None).await;
    let setup = Setup::new().await;
    // A rule that would like to change it must not break it.
    setup
        .rules(vec![rule(
            vec![],
            vec![REPLACE(MessageKind::Response, "x", "y")],
        )])
        .await;
    let (session, proxy) = setup.start(&[], None).await;
    let answer = ask(&proxy, &get(origin, "/big")).await;
    let (_, body) = answer.split_once("\r\n\r\n").unwrap();
    assert!(body.len() == BIG && body.bytes().all(|b| b == b'x'));
    let seen = setup.wait(session, "size:>1000").await;
    let response = seen.response.unwrap();
    assert_eq!((response.body_bytes, response.body_cut), (BIG as u64, true));
    assert!(seen.effects[0].text.contains("too large"));
}

#[tokio::test]
async fn a_websocket_passes_through() {
    let origin = start_origin(None).await;
    let setup = Setup::new().await;
    let (session, proxy) = setup.start(&[], None).await;
    let mut stream = TcpStream::connect(&proxy).await.unwrap();
    let request = format!(
        "GET http://{origin}/socket HTTP/1.1\r\nHost: {origin}\r\nConnection: Upgrade\r\n\
         Upgrade: websocket\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(stream.read_u8().await.unwrap());
    }
    assert!(head.starts_with(b"HTTP/1.1 101"));
    stream.write_all(b"hello").await.unwrap();
    let mut answer = [0; 5];
    stream.read_exact(&mut answer).await.unwrap();
    assert_eq!(&answer, b"olleh");
    drop(stream);
    let seen = setup.wait(session, "status:101 size:>0").await;
    assert_eq!(seen.request.body_bytes, 5);
}

#[tokio::test]
async fn only_proxy_requests_are_answered() {
    let setup = Setup::new().await;
    let (session, proxy) = setup.start(&[], None).await;
    assert!(proxy.starts_with("127.0.0.1:"));
    // A website that is open in a browser could ask for this address.
    let direct = format!("GET / HTTP/1.1\r\nHost: {proxy}\r\nConnection: close\r\n\r\n");
    assert!(ask(&proxy, &direct).await.starts_with("HTTP/1.1 400"));
    let itself = get(proxy.parse().unwrap(), "/");
    assert!(ask(&proxy, &itself).await.starts_with("HTTP/1.1 508"));
    let nobody = "GET http://127.0.0.1:1/ HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n";
    assert!(ask(&proxy, nobody).await.starts_with("HTTP/1.1 502"));
    let all = setup.all(session, "").await;
    assert_eq!(all.len(), 1);
    assert!(matches!(&all[0].state, ExchangeState::Failed { reason }
        if reason.contains("cannot be reached")));
    assert!(
        setup.inspector.start(settings(vec![])).await.is_err(),
        "runs already"
    );
    setup.inspector.stop().await.unwrap();
    let wrong = settings(vec!["https://example.com/".to_owned()]);
    assert!(setup.inspector.start(wrong.clone()).await.is_err());
    assert!(setup.inspector.configure(wrong).await.is_err());
    let right = HttpSettings {
        port: 4_321,
        ..settings(vec![])
    };
    setup.inspector.configure(right.clone()).await.unwrap();
    let status = setup.inspector.status().await.unwrap();
    assert_eq!((status.settings, status.running), (right, None));
}

#[tokio::test]
async fn the_user_can_write_repeat_and_hold_requests() {
    let origin = start_origin(None).await;
    let setup = Setup::new().await;
    let composed = |url: String| ComposedRequest {
        method: "POST".into(),
        url,
        headers: vec![Header {
            name: "X-Mine".into(),
            value: "1".into(),
        }],
        body: "text".into(),
    };
    let url = format!("http://{origin}/echo");
    assert!(
        setup
            .inspector
            .compose(composed(url.clone()))
            .await
            .is_err(),
        "not running"
    );
    let (session, _) = setup.start(&[], None).await;
    assert!(
        setup
            .inspector
            .compose(composed("nonsense".into()))
            .await
            .is_err()
    );
    let id = setup.inspector.compose(composed(url)).await.unwrap();
    setup.wait(session, "status:200").await;
    let first = setup.inspector.get(session, id).await.unwrap();
    assert!(text(&first.response_body).contains("x-mine: 1"));
    assert!(text(&first.response_body).ends_with("text"));

    setup
        .inspector
        .hold(Some(MessageKind::Response))
        .await
        .unwrap();
    let again = setup.inspector.replay(session, id).await.unwrap();
    let held = setup.wait(session, "is:paused").await;
    assert_eq!((held.id, held.status), (again, Some(200)));
    setup.inspector.hold(None).await.unwrap();
    let go = BreakpointAnswer::Continue { edited: None };
    setup.inspector.answer(again, go).await.unwrap();
    for _ in 0..100 {
        if setup.all(session, "is:paused").await.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let second = setup.inspector.get(session, again).await.unwrap();
    assert_eq!(second.response_body.content, first.response_body.content);

    let mut mine = rule(
        vec![when(HttpField::Path, HttpOperator::Equals, "/echo")],
        vec![HttpAction::Hide],
    );
    let found = setup.inspector.try_rule(session, &mine).await.unwrap();
    assert_eq!((found.matching, found.unsure, found.total), (2, 0, 2));
    mine.conditions
        .push(when(HttpField::ResponseBody, HttpOperator::Contains, "a"));
    let found = setup.inspector.try_rule(session, &mine).await.unwrap();
    assert_eq!((found.matching, found.unsure), (0, 2));
}

#[tokio::test]
async fn requests_go_through_the_proxy_that_was_there_before() {
    let folder = tempfile::tempdir().unwrap();
    let real = Arc::new(Place::new(folder.path().to_owned()).create().unwrap());
    let secure = start_origin(Some(Arc::clone(&real))).await;
    let company = Setup::new().await;
    let (seen, address) = company.start(&[], None).await;
    let setup = Setup::new().await;
    let (_, proxy) = setup.start(&[], Some(real.certificate())).await;
    // This computer is normally contacted directly, so the test names it differently.
    let upstream = Upstream::parse(&address, "").unwrap().unwrap();
    assert!(!upstream.serves("127.0.0.1") && upstream.serves("example.com"));
    let running = setup.inspector.running.lock().await;
    running.as_ref().unwrap().proxy.go_through(upstream);
    drop(running);
    let refused = "GET http://nowhere.invalid/ HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n";
    assert!(ask(&proxy, refused).await.starts_with("HTTP/1.1 502"));
    let passed = company.wait(seen, "host:nowhere.invalid is:failed").await;
    assert_eq!(passed.url, "http://nowhere.invalid/");
    let connect = "CONNECT nowhere.invalid:443 HTTP/1.1\r\nConnection: close\r\n\r\n";
    assert!(ask(&proxy, connect).await.contains("refused: HTTP/1.1 502"));
    let _ = secure;
}

#[tokio::test]
async fn deleted_requests_are_gone_for_good_and_others_stay_correct() {
    let origin = start_origin(None).await;
    let setup = Setup::new().await;
    let (session, proxy) = setup.start(&[], None).await;
    for path in ["/a", "/b", "/missing", "/c"] {
        ask(&proxy, &get(origin, path)).await;
    }
    setup.wait(session, "url:/c status:200").await;
    let before = setup.inspector.list(session, "", 0).await.unwrap();
    assert_eq!(before.total, 4);

    // One that is still held cannot be deleted, and changes to it hit the right request.
    setup
        .inspector
        .hold(Some(MessageKind::Request))
        .await
        .unwrap();
    let request = get(origin, "/held");
    let asked = tokio::spawn({
        let proxy = proxy.clone();
        async move { ask(&proxy, &request).await }
    });
    let held = setup.wait(session, "is:paused").await;
    let ids = [0, 2, held.id, 99];
    let deleted = setup.inspector.delete_requests(session, &ids).await;
    assert_eq!(deleted.unwrap(), 2);
    let page = setup
        .inspector
        .list(session, "", before.version)
        .await
        .unwrap();
    assert_eq!(page.removed, [0, 2]);
    setup.inspector.hold(None).await.unwrap();
    let go = BreakpointAnswer::Continue { edited: None };
    setup.inspector.answer(held.id, go).await.unwrap();
    asked.await.unwrap();
    assert_eq!(
        setup.wait(session, "url:/held status:200").await.id,
        held.id
    );
    // Numbers are not used again.
    ask(&proxy, &get(origin, "/next")).await;
    assert_eq!(
        setup.wait(session, "url:/next status:200").await.id,
        held.id + 1
    );

    // Deleting right after the answer, while it may still be on its way to the disk.
    for _ in 0..20 {
        ask(&proxy, &get(origin, "/quick")).await;
        let quick = setup.wait(session, "url:/quick status:200 size:>0").await;
        while setup
            .inspector
            .delete_requests(session, &[quick.id])
            .await
            .unwrap()
            == 0
        {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }
    setup.inspector.stop().await.unwrap();
    *lock(&setup.inspector.opened) = None;
    let left: Vec<_> = setup.all(session, "").await;
    let paths: Vec<_> = left.iter().map(|e| e.path.as_str()).collect();
    assert_eq!(
        paths,
        ["/b", "/c", "/held", "/next"],
        "nothing deleted comes back"
    );
    assert!(setup.inspector.get(session, 0).await.is_err());

    let one = [left[0].id];
    let path = setup
        .inspector
        .export(session, "", Some(&one), setup.folder.path());
    let har = std::fs::read_to_string(path.await.unwrap()).unwrap();
    assert!(har.contains("/b\"") && !har.contains("/held"));
    let ids: Vec<_> = left.iter().map(|e| e.id).collect();
    assert_eq!(
        setup
            .inspector
            .delete_requests(session, &ids)
            .await
            .unwrap(),
        4
    );
    assert!(setup.inspector.sessions().await.unwrap().is_empty());
}
