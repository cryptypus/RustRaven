use std::{
    collections::{HashMap, HashSet},
    net::IpAddr,
};

use rustraven_core::{EventKind, EventSource, NewEvent, Severity, Timestamp, fields};
use rustraven_platform::{Connection, Endpoint, Protocol, TcpState};
use rustraven_telemetry::{Collector, CollectorError, CollectorInfo, Context};
use serde_json::{Map, Value};

use crate::{
    ProcessInfo, ProcessMonitor,
    collector::{INTERVAL, failed, identity},
};

const ID: &str = "network";
const CONNECTED: u32 = 1;

/// Reports connections to other computers, by comparing the list of connections.
pub struct ConnectionCollector;

/// PID, local and remote end. Windows keeps a combination unique while it is in use.
type Key = (u32, (String, u16), (String, u16));

impl Collector for ConnectionCollector {
    fn id(&self) -> &'static str {
        ID
    }

    fn info(&self) -> CollectorInfo {
        CollectorInfo {
            name: "Network connections".to_owned(),
            description: "New TCP connections between programs and other computers, checked \
                          every two seconds. A connection that lasts less than that can be \
                          missed, and UDP traffic is not seen."
                .to_owned(),
            requirement: None,
            kinds: vec![EventKind::NetworkConnection],
        }
    }

    fn run(&self, context: &Context) -> Result<(), CollectorError> {
        let mut monitor = ProcessMonitor::default();
        let mut open: HashSet<Key> = current()?.into_keys().collect();
        context.ready();
        while !context.wait(INTERVAL) {
            let connections = current()?;
            let seen_at = Timestamp::now();
            let new: Vec<_> = connections
                .iter()
                .filter(|(key, _)| !open.contains(*key))
                .collect();
            if !new.is_empty() {
                let snapshot = monitor.take().map_err(failed)?;
                for (key, connection) in new {
                    let owner = snapshot
                        .find(connection.pid)
                        .filter(|owner| existed(owner, seen_at));
                    context.deliver(event(key, connection, owner, seen_at))?;
                }
            }
            open = connections.into_keys().collect();
        }
        Ok(())
    }
}

/// Whether the process already had its PID when the connections were listed. If it still
/// runs and is older than that, no other process can have owned the connection.
fn existed(process: &ProcessInfo, at: Timestamp) -> bool {
    process.created_at.is_some_and(|created| created <= at)
}

fn current() -> Result<HashMap<Key, Connection>, CollectorError> {
    let connections = rustraven_platform::connections().map_err(failed)?;
    Ok(connections
        .into_iter()
        .filter_map(|connection| Some((key(&connection)?, connection)))
        .collect())
}

/// `None` for anything but an established connection to another computer.
fn key(connection: &Connection) -> Option<Key> {
    let remote = connection.remote.as_ref()?;
    let address: IpAddr = remote.address.parse().ok()?;
    let elsewhere = !address.to_canonical().is_loopback() && !address.is_unspecified();
    let end = |endpoint: &Endpoint| (endpoint.address.clone(), endpoint.port);
    (connection.protocol == Protocol::Tcp
        && connection.state == Some(TcpState::Established)
        && elsewhere)
        .then(|| (connection.pid, end(&connection.local), end(remote)))
}

fn event(
    key: &Key,
    connection: &Connection,
    owner: Option<&ProcessInfo>,
    seen_at: Timestamp,
) -> NewEvent {
    let (pid, local, remote) = key;
    let mut all = owner.map_or_else(
        || Map::from_iter([(fields::PROCESS_PID.to_owned(), Value::from(*pid))]),
        identity,
    );
    let mut set = |name: &str, value: Value| {
        all.insert(name.to_owned(), value);
    };
    set(fields::NETWORK_PROTOCOL, "tcp".into());
    set(fields::LOCAL_ADDRESS, local.0.clone().into());
    set(fields::LOCAL_PORT, local.1.into());
    set(fields::REMOTE_ADDRESS, remote.0.clone().into());
    set(fields::REMOTE_PORT, remote.1.into());
    let name = owner.map_or_else(|| format!("Process {pid}"), |owner| owner.name.clone());
    let target = if remote.0.contains(':') {
        format!("[{}]:{}", remote.0, remote.1)
    } else {
        format!("{}:{}", remote.0, remote.1)
    };
    let owner_key = owner.map(|owner| owner.key);
    let created = owner_key
        .and_then(|key| key.created_filetime)
        .map_or_else(|| "unknown".to_owned(), |created| created.to_string());
    NewEvent {
        kind: EventKind::NetworkConnection,
        severity: Severity::Info,
        source: EventSource {
            collector: ID.to_owned(),
            provider: "TCP connection table".to_owned(),
            event_id: CONNECTED,
        },
        occurred_at: seen_at,
        process: owner_key,
        // The table does not say which side opened the connection.
        summary: format!("{name} is connected to {target}"),
        normalized: Value::Object(all),
        raw: None,
        dedup_key: Some(format!(
            "connection:{pid}:{created}:{}:{}-{target}:{}",
            connection.local.address,
            local.1,
            seen_at.as_micros()
        )),
    }
}

#[cfg(test)]
mod tests {
    use std::{
        cell::RefCell,
        net::{TcpListener, TcpStream, UdpSocket},
        time::{Duration, Instant},
    };

    use rustraven_telemetry::collect_for_test;

    use super::*;

    fn connection(remote: Option<&str>, state: TcpState) -> Connection {
        let end = |address: &str, port| Endpoint {
            address: address.to_owned(),
            port,
        };
        Connection {
            pid: 8,
            protocol: Protocol::Tcp,
            local: end("192.0.2.1", 50_000),
            remote: remote.map(|address| end(address, 443)),
            state: Some(state),
        }
    }

    #[test]
    fn only_established_connections_to_other_computers_count() {
        let counts = |remote, state| key(&connection(remote, state)).is_some();
        assert!(counts(Some("198.51.100.7"), TcpState::Established));
        assert!(counts(Some("2001:db8::7"), TcpState::Established));
        assert!(!counts(Some("198.51.100.7"), TcpState::Connecting));
        for local in ["127.0.0.1", "::1", "::ffff:127.0.0.1", "0.0.0.0"] {
            assert!(!counts(Some(local), TcpState::Established), "{local}");
        }
        assert!(!counts(None, TcpState::Listening));
    }

    #[test]
    fn an_owner_that_could_be_another_process_is_left_out() {
        let connection = connection(Some("2001:db8::7"), TcpState::Established);
        let key = key(&connection).unwrap();
        let event = event(&key, &connection, None, Timestamp::from_micros(5));
        assert_eq!(event.process, None);
        assert_eq!(event.normalized[fields::PROCESS_PID], 8);
        assert_eq!(event.normalized.get(fields::PROCESS_NAME), None);
        assert_eq!(event.summary, "Process 8 is connected to [2001:db8::7]:443");
    }

    /// The address of this computer on its network. Choosing it sends nothing.
    fn own_address() -> Option<IpAddr> {
        let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
        socket.connect("192.0.2.1:9").ok()?;
        Some(socket.local_addr().ok()?.ip())
    }

    #[test]
    fn a_new_connection_is_reported_once_with_its_owner() {
        // Without a network there is no address besides the loopback one.
        let Some(address) = own_address().filter(|a| !a.is_loopback()) else {
            return;
        };
        let listener = TcpListener::bind((address, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let started = Instant::now();
        let client = RefCell::new(None);
        let to_listener = |event: &&NewEvent| event.normalized[fields::REMOTE_PORT] == port;
        let (result, events) =
            collect_for_test(&ConnectionCollector, Duration::from_secs(7), |_| {
                if client.borrow().is_none() && started.elapsed() > Duration::from_secs(1) {
                    let stream = TcpStream::connect((address, port)).unwrap();
                    *client.borrow_mut() = Some(stream);
                }
                false
            });
        assert_eq!(result, Ok(()));
        let found: Vec<_> = events.iter().filter(to_listener).collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].process.unwrap().pid, std::process::id());
        let local = client.borrow().as_ref().unwrap().local_addr().unwrap();
        assert_eq!(found[0].normalized[fields::LOCAL_PORT], local.port());
        assert!(found[0].normalized[fields::PROCESS_PATH].is_string());
    }
}
