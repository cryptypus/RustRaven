//! Records packets to a file and keeps a list of them for viewing.

use std::{
    collections::{HashMap, HashSet},
    fs, io,
    net::IpAddr,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, RwLock,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, UNIX_EPOCH},
};

use rustraven_core::Timestamp;
use rustraven_platform::{CaptureEvent, CaptureSource, PacketCapture, Protocol, connections};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{
    decode::{Decoded, Layer, decode},
    file::{self, Stored, Writer},
};
use crate::{Filter, TrafficError};

pub const FIELDS: &[&str] = &[
    "ip",
    "source",
    "destination",
    "port",
    "protocol",
    "process",
    "host",
    "length",
    "direction",
    "connection",
    "interface",
];

const EXTENSION: &str = "pcapng";
/// Packets waiting to be written. More than that are counted as missed.
const WAITING: usize = 16_384;
const MAX_PACKETS: usize = 1_000_000;
const MAX_MEGABYTES: u32 = 4_096;
/// How many packets one request looks at, so that each answers quickly.
const SCANNED: usize = 100_000;
const MAX_ROWS: usize = 5_000;
const FLUSH: Duration = Duration::from_millis(500);
const PROCESS_COMMENT: &str = "Process: ";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PacketStatus {
    /// The capture that is running now.
    pub running: Option<CaptureInfo>,
    /// Why the last capture ended by itself, if it did.
    pub ended: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CaptureInfo {
    #[ts(type = "number")]
    pub session: i64,
    pub started_at: Timestamp,
    #[ts(type = "number")]
    pub size_bytes: u64,
    /// Known while a capture runs or is open.
    #[ts(type = "number | null")]
    pub packets: Option<u64>,
    #[ts(type = "number")]
    pub missed: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PacketRow {
    pub index: u32,
    pub time: Timestamp,
    pub outgoing: bool,
    pub source: String,
    pub destination: String,
    pub protocol: String,
    pub length: u32,
    pub info: String,
    /// Number of the connection it belongs to.
    pub flow: Option<u32>,
    pub process: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PacketPage {
    pub packets: Vec<PacketRow>,
    /// Ask for the packets after this one next.
    pub next: u32,
    pub total: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct FlowInfo {
    pub id: u32,
    pub protocol: String,
    pub client: String,
    pub server: String,
    /// As the client named it before encryption started, or looked it up.
    pub server_name: Option<String>,
    pub process: Option<String>,
    #[ts(type = "number")]
    pub packets: u64,
    #[ts(type = "number")]
    pub client_bytes: u64,
    #[ts(type = "number")]
    pub server_bytes: u64,
    pub started_at: Timestamp,
    pub last_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PacketDetail {
    pub packet: PacketRow,
    pub interface: String,
    pub layers: Vec<Layer>,
    pub bytes: Vec<u8>,
    pub flow: Option<FlowInfo>,
}

struct Row {
    stored: Stored,
    source: Option<IpAddr>,
    destination: Option<IpAddr>,
    ports: Option<(u16, u16)>,
    protocol: &'static str,
    info: Box<str>,
    flow: Option<u32>,
}

type EndpointKey = (IpAddr, u16);

struct Flow {
    protocol: &'static str,
    client: EndpointKey,
    server: EndpointKey,
    server_name: Option<String>,
    process: Option<String>,
    packets: u64,
    client_bytes: u64,
    server_bytes: u64,
    first: i64,
    last: i64,
}

#[derive(Default)]
struct Data {
    interfaces: Vec<String>,
    rows: Vec<Row>,
    flows: Vec<Flow>,
    by_endpoints: HashMap<(&'static str, EndpointKey, EndpointKey), u32>,
    size: u64,
}

fn endpoint((address, port): EndpointKey) -> String {
    match address {
        IpAddr::V4(a) => format!("{a}:{port}"),
        IpAddr::V6(a) => format!("[{a}]:{port}"),
    }
}

impl Data {
    /// Returns the connection and whether it is new.
    fn flow(&mut self, d: &Decoded, stored: &Stored) -> Option<(u32, bool)> {
        let (protocol, from, to) = d.ports?;
        let (from, to) = ((d.source?, from), (d.destination?, to));
        let key = (protocol, from.min(to), from.max(to));
        let known = self.by_endpoints.get(&key).copied();
        let id = known.unwrap_or(self.flows.len() as u32);
        if known.is_none() {
            // Clients use high ports. If both are, whoever spoke first is the client.
            let (client, server) = if from.1 < to.1 && from.1 < 1_024 {
                (to, from)
            } else {
                (from, to)
            };
            self.by_endpoints.insert(key, id);
            self.flows.push(Flow {
                protocol,
                client,
                server,
                server_name: None,
                process: None,
                packets: 0,
                client_bytes: 0,
                server_bytes: 0,
                first: stored.micros,
                last: stored.micros,
            });
        }
        let flow = self.flows.get_mut(id as usize)?;
        flow.packets += 1;
        flow.last = stored.micros;
        if flow.client == from {
            flow.client_bytes += u64::from(stored.length);
        } else {
            flow.server_bytes += u64::from(stored.length);
        }
        if flow.server_name.is_none() {
            flow.server_name.clone_from(&d.server_name);
        }
        Some((id, known.is_none()))
    }

    fn add(&mut self, stored: Stored, decoded: Decoded, flow: Option<u32>) {
        self.rows.push(Row {
            source: decoded.source,
            destination: decoded.destination,
            ports: decoded.ports.map(|(_, from, to)| (from, to)),
            protocol: decoded.protocol,
            info: decoded.info.into(),
            flow,
            stored,
        });
    }

    fn row(&self, index: usize) -> Option<PacketRow> {
        let row = self.rows.get(index)?;
        let place = |address: Option<IpAddr>, port: Option<u16>| match (address, port) {
            (Some(address), Some(port)) => endpoint((address, port)),
            (Some(address), None) => address.to_string(),
            _ => String::new(),
        };
        Some(PacketRow {
            index: index as u32,
            time: Timestamp::from_micros(row.stored.micros),
            outgoing: row.stored.outgoing,
            source: place(row.source, row.ports.map(|p| p.0)),
            destination: place(row.destination, row.ports.map(|p| p.1)),
            protocol: row.protocol.to_owned(),
            length: row.stored.length,
            info: row.info.to_string(),
            flow: row.flow,
            process: self.flow_of(row).and_then(|f| f.process.clone()),
        })
    }

    fn flow_of(&self, row: &Row) -> Option<&Flow> {
        self.flows.get(row.flow? as usize)
    }

    fn matches(&self, row: &Row, filter: &Filter) -> bool {
        let flow = self.flow_of(row);
        let addresses = |a: Option<IpAddr>| a.map(|a| a.to_string());
        filter.matches(|field| {
            let values: Vec<Option<String>> = match field {
                Some("ip") => vec![addresses(row.source), addresses(row.destination)],
                Some("source") => vec![addresses(row.source)],
                Some("destination") => vec![addresses(row.destination)],
                Some("port") => row.ports.map_or(vec![], |(a, b)| {
                    vec![Some(a.to_string()), Some(b.to_string())]
                }),
                Some("protocol") => vec![
                    Some(row.protocol.to_owned()),
                    flow.map(|f| f.protocol.to_owned()),
                ],
                Some("process") => vec![flow.and_then(|f| f.process.clone())],
                Some("host") => vec![flow.and_then(|f| f.server_name.clone())],
                Some("length") => vec![Some(row.stored.length.to_string())],
                Some("direction") => {
                    vec![Some(
                        if row.stored.outgoing { "out" } else { "in" }.to_owned(),
                    )]
                }
                Some("connection") => vec![row.flow.map(|f| f.to_string())],
                Some("interface") => {
                    vec![self.interfaces.get(row.stored.interface as usize).cloned()]
                }
                _ => vec![Some(format!(
                    "{} {} {} {} {}",
                    row.protocol,
                    row.info,
                    addresses(row.source).unwrap_or_default(),
                    addresses(row.destination).unwrap_or_default(),
                    flow.and_then(|f| f.process.as_deref()).unwrap_or_default(),
                ))],
            };
            values.into_iter().flatten().collect()
        })
    }
}

/// A capture in memory, running or opened from its file.
struct Session {
    id: i64,
    path: PathBuf,
    data: RwLock<Data>,
    missed: AtomicU64,
}

impl Session {
    fn read(&self) -> std::sync::RwLockReadGuard<'_, Data> {
        self.data.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, Data> {
        self.data.write().unwrap_or_else(PoisonError::into_inner)
    }

    fn info(&self) -> CaptureInfo {
        let data = self.read();
        CaptureInfo {
            session: self.id,
            started_at: Timestamp::from_micros(self.id),
            size_bytes: data.size,
            packets: Some(data.rows.len() as u64),
            missed: self.missed.load(Ordering::Relaxed),
        }
    }

    fn open(path: PathBuf, id: i64) -> io::Result<Self> {
        let mut data = Data {
            size: fs::metadata(&path)?.len(),
            ..Data::default()
        };
        let interfaces = file::read(&path, |stored, bytes, comment| {
            if data.rows.len() == MAX_PACKETS {
                return;
            }
            let decoded = decode(bytes, stored.ethernet);
            let flow = data.flow(&decoded, &stored).map(|(id, _)| id);
            let process = comment.and_then(|c| c.strip_prefix(PROCESS_COMMENT));
            if let (Some(flow), Some(process)) = (flow, process)
                && let Some(flow) = data.flows.get_mut(flow as usize)
            {
                flow.process = Some(process.to_owned());
            }
            data.add(stored, decoded, flow);
        })?;
        data.interfaces = interfaces;
        Ok(Self {
            id,
            path,
            data: RwLock::new(data),
            missed: AtomicU64::new(0),
        })
    }
}

/// Which process uses a local port. Asked for again when a connection is new.
#[derive(Default)]
struct Owners {
    by_port: HashMap<(Protocol, u16), u32>,
    names: HashMap<u32, String>,
    read_at: Option<Instant>,
}

impl Owners {
    const PAUSE: Duration = Duration::from_millis(300);

    fn find(&mut self, protocol: &str, port: u16) -> Option<String> {
        let protocol = match protocol {
            "tcp" => Protocol::Tcp,
            _ => Protocol::Udp,
        };
        if !self.by_port.contains_key(&(protocol, port))
            && self.read_at.is_none_or(|at| at.elapsed() > Self::PAUSE)
        {
            self.read_at = Some(Instant::now());
            // Numbers can be used again by other programs, so nothing old is kept.
            self.names.clear();
            self.by_port = connections()
                .unwrap_or_default()
                .into_iter()
                .filter(|c| c.pid != 0)
                .map(|c| ((c.protocol, c.local.port), c.pid))
                .collect();
        }
        let pid = *self.by_port.get(&(protocol, port))?;
        let name = self.names.entry(pid).or_insert_with(|| {
            rustraven_platform::process_origin(pid).map_or_else(String::new, |p| p.name)
        });
        (!name.is_empty()).then(|| format!("{name} ({pid})"))
    }
}

struct Waiting {
    source: u32,
    micros: i64,
    outgoing: bool,
    ethernet: bool,
    data: Vec<u8>,
}

struct Running {
    session: Arc<Session>,
    capture: Arc<Mutex<Option<PacketCapture>>>,
    writer: JoinHandle<()>,
}

/// All captures: the running one, the open one, and those in files.
pub struct Captures {
    folder: PathBuf,
    running: Mutex<Option<Running>>,
    opened: Mutex<Option<Arc<Session>>>,
    ended: Arc<Mutex<Option<String>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Captures {
    /// Files are kept in `folder`, which is created with the first capture.
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            running: Mutex::default(),
            opened: Mutex::default(),
            ended: Arc::default(),
        }
    }

    pub fn sources() -> Result<Vec<CaptureSource>, TrafficError> {
        Ok(rustraven_platform::capture_sources()?)
    }

    /// Records until `stop`, or until the file has reached its size.
    pub fn start(&self, source: Option<u32>, megabytes: u32) -> Result<(), TrafficError> {
        if !(1..=MAX_MEGABYTES).contains(&megabytes) {
            return Err(TrafficError::Invalid(format!(
                "Choose a size from 1 to {MAX_MEGABYTES} MB"
            )));
        }
        let mut running = lock(&self.running);
        if running.as_ref().is_some_and(|r| !r.writer.is_finished()) {
            return Err(TrafficError::Invalid("A capture is running already".into()));
        }
        let sources = Self::sources()?;
        fs::create_dir_all(&self.folder)?;
        let (session, sender, writer) = self.record(sources, megabytes)?;
        let missed = Arc::clone(&session.session);
        let capture = PacketCapture::start(source, move |event| match event {
            CaptureEvent::Packet(p) => {
                let waiting = Waiting {
                    source: p.source,
                    micros: Timestamp::from_filetime(p.filetime).as_micros(),
                    outgoing: p.outgoing,
                    ethernet: p.ethernet,
                    data: p.data.to_vec(),
                };
                if sender.try_send(waiting).is_err() {
                    missed.missed.fetch_add(1, Ordering::Relaxed);
                }
            }
            CaptureEvent::Missed(count) => {
                missed.missed.fetch_add(count, Ordering::Relaxed);
            }
        });
        let capture = match capture {
            Ok(capture) => capture,
            Err(error) => {
                // The failed start dropped the sending side, so the writer ends.
                let _ = writer.join();
                let _ = fs::remove_file(&session.session.path);
                return Err(error.into());
            }
        };
        *lock(&session.capture) = Some(capture);
        *lock(&self.opened) = Some(Arc::clone(&session.session));
        *running = Some(Running {
            session: session.session,
            capture: session.capture,
            writer,
        });
        Ok(())
    }

    /// Starts the thread that writes packets. It ends when the sender is dropped.
    fn record(
        &self,
        sources: Vec<CaptureSource>,
        megabytes: u32,
    ) -> Result<(Recording, mpsc::SyncSender<Waiting>, JoinHandle<()>), TrafficError> {
        let id = Timestamp::now().as_micros();
        let path = self.folder.join(format!("{id}.{EXTENSION}"));
        let file = Writer::create(&path)?;
        let session = Arc::new(Session {
            id,
            path,
            data: RwLock::default(),
            missed: AtomicU64::new(0),
        });
        let capture: Arc<Mutex<Option<PacketCapture>>> = Arc::default();
        let (sender, receiver) = mpsc::sync_channel(WAITING);
        let recorder = Recorder {
            session: Arc::clone(&session),
            file,
            sources,
            interfaces: HashMap::new(),
            owners: Owners::default(),
            named: HashSet::new(),
            limit: u64::from(megabytes) * 1024 * 1024,
        };
        let ended = Arc::clone(&self.ended);
        *lock(&ended) = None;
        let slot = Arc::clone(&capture);
        let writer = thread::Builder::new()
            .name("packets".to_owned())
            .spawn(move || {
                if let Err(reason) = recorder.run(&receiver) {
                    *lock(&ended) = Some(reason);
                    // Ends the capture. It waits for the callback, which never blocks.
                    let capture = lock(&slot).take();
                    drop(capture);
                }
            })?;
        Ok((Recording { session, capture }, sender, writer))
    }

    pub fn stop(&self) {
        let Some(running) = lock(&self.running).take() else {
            return;
        };
        // Dropping it closes the channel, which lets the writer finish.
        let capture = lock(&running.capture).take();
        drop(capture);
        let _ = running.writer.join();
    }

    pub fn status(&self) -> PacketStatus {
        let running = lock(&self.running);
        PacketStatus {
            running: running
                .as_ref()
                .filter(|r| !r.writer.is_finished())
                .map(|r| r.session.info()),
            ended: lock(&self.ended).clone(),
        }
    }

    /// Finished captures, latest first.
    pub fn sessions(&self) -> Result<Vec<CaptureInfo>, TrafficError> {
        let running = self.status().running.map(|r| r.session);
        let entries = match fs::read_dir(&self.folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let opened = lock(&self.opened).clone();
        let mut found: Vec<_> = entries
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                let id = session_id(&path)?;
                if let Some(open) = opened.as_ref().filter(|o| o.id == id) {
                    return Some(open.info());
                }
                Some(CaptureInfo {
                    session: id,
                    started_at: Timestamp::from_micros(id),
                    size_bytes: entry.metadata().ok()?.len(),
                    packets: None,
                    missed: 0,
                })
            })
            .filter(|info| Some(info.session) != running)
            .collect();
        found.sort_by_key(|info| std::cmp::Reverse(info.session));
        Ok(found)
    }

    fn session(&self, id: i64) -> Result<Arc<Session>, TrafficError> {
        let mut opened = lock(&self.opened);
        if let Some(session) = opened.as_ref().filter(|s| s.id == id) {
            return Ok(Arc::clone(session));
        }
        if let Some(running) = lock(&self.running).as_ref().filter(|r| r.session.id == id) {
            return Ok(Arc::clone(&running.session));
        }
        let path = self.folder.join(format!("{id}.{EXTENSION}"));
        let session = Session::open(path, id).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => TrafficError::Missing("The capture"),
            _ => error.into(),
        })?;
        Ok(Arc::clone(opened.insert(Arc::new(session))))
    }

    /// Packets after number `after` that fit the filter.
    pub fn list(
        &self,
        session: i64,
        filter: &str,
        after: u32,
        limit: u32,
    ) -> Result<PacketPage, TrafficError> {
        let filter = parse(filter)?;
        let session = self.session(session)?;
        let data = session.read();
        let limit = (limit as usize).min(MAX_ROWS);
        let start = (after as usize).min(data.rows.len());
        let mut next = start;
        let mut packets = Vec::new();
        for (index, row) in data.rows.iter().enumerate().skip(start).take(SCANNED) {
            if packets.len() == limit {
                break;
            }
            next = index + 1;
            if data.matches(row, &filter) {
                packets.extend(data.row(index));
            }
        }
        Ok(PacketPage {
            packets,
            next: next as u32,
            total: data.rows.len() as u32,
        })
    }

    pub fn get(&self, session: i64, index: u32) -> Result<PacketDetail, TrafficError> {
        let session = self.session(session)?;
        let data = session.read();
        let missing = || TrafficError::Missing("The packet");
        let row = data.rows.get(index as usize).ok_or_else(missing)?;
        let bytes = file::read_bytes(&session.path, &row.stored).map_err(|error| {
            // The latest packets are written to disk twice a second.
            match error.kind() {
                io::ErrorKind::UnexpectedEof => {
                    TrafficError::Invalid("The packet is being saved. Try again".into())
                }
                _ => error.into(),
            }
        })?;
        let flow = data.flow_of(row).zip(row.flow).map(|(f, id)| FlowInfo {
            id,
            protocol: f.protocol.to_uppercase(),
            client: endpoint(f.client),
            server: endpoint(f.server),
            server_name: f.server_name.clone(),
            process: f.process.clone(),
            packets: f.packets,
            client_bytes: f.client_bytes,
            server_bytes: f.server_bytes,
            started_at: Timestamp::from_micros(f.first),
            last_at: Timestamp::from_micros(f.last),
        });
        let interface = data.interfaces.get(row.stored.interface as usize).cloned();
        Ok(PacketDetail {
            packet: data.row(index as usize).ok_or_else(missing)?,
            interface: interface.unwrap_or_default(),
            layers: decode(&bytes, row.stored.ethernet).layers,
            bytes,
            flow,
        })
    }

    pub fn delete(&self, session: i64) -> Result<(), TrafficError> {
        if self.status().running.is_some_and(|r| r.session == session) {
            return Err(TrafficError::Invalid("Stop the capture first".into()));
        }
        lock(&self.opened).take_if(|s| s.id == session);
        match fs::remove_file(self.folder.join(format!("{session}.{EXTENSION}"))) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Err(TrafficError::Missing("The capture"))
            }
            other => Ok(other?),
        }
    }

    pub fn delete_before(&self, cutoff: Timestamp) -> Result<(), TrafficError> {
        for info in self.sessions()? {
            if info.started_at < cutoff {
                self.delete(info.session)?;
            }
        }
        Ok(())
    }

    /// Copies the packets that fit the filter to a new file in `folder`.
    pub fn export(
        &self,
        session: i64,
        filter: &str,
        folder: &Path,
    ) -> Result<PathBuf, TrafficError> {
        let filter = parse(filter)?;
        let session = self.session(session)?;
        let data = session.read();
        let target = folder.join(format!("rustraven-packets-{}.{EXTENSION}", file_time()));
        let mut writer = Writer::create(&target)?;
        let ethernet: HashMap<u32, bool> = data
            .rows
            .iter()
            .map(|r| (r.stored.interface, r.stored.ethernet))
            .collect();
        for (number, name) in data.interfaces.iter().enumerate() {
            let ethernet = ethernet.get(&(number as u32)).copied().unwrap_or(true);
            writer.interface(name, ethernet)?;
        }
        let mut named = HashSet::new();
        for row in data.rows.iter().filter(|row| data.matches(row, &filter)) {
            let s = &row.stored;
            let bytes = file::read_bytes(&session.path, s)?;
            let process = data
                .flow_of(row)
                .and_then(|f| f.process.as_ref())
                .filter(|_| named.insert(row.flow))
                .map(|p| format!("{PROCESS_COMMENT}{p}"));
            writer.packet(
                s.interface,
                s.micros,
                s.outgoing,
                &bytes,
                process.as_deref(),
            )?;
        }
        writer.flush()?;
        Ok(target)
    }
}

impl Drop for Captures {
    fn drop(&mut self) {
        self.stop();
    }
}

struct Recording {
    session: Arc<Session>,
    capture: Arc<Mutex<Option<PacketCapture>>>,
}

fn parse(filter: &str) -> Result<Filter, TrafficError> {
    Filter::parse(filter, FIELDS).map_err(|e| TrafficError::Invalid(e.to_string()))
}

fn session_id(path: &Path) -> Option<i64> {
    let known = path.extension()?.eq_ignore_ascii_case(EXTENSION);
    let id = path.file_stem()?.to_str()?.parse().ok()?;
    known.then_some(id)
}

/// Writes what arrives and adds it to the list.
struct Recorder {
    session: Arc<Session>,
    file: Writer,
    sources: Vec<CaptureSource>,
    /// Numbers within the file.
    interfaces: HashMap<(u32, bool), u32>,
    owners: Owners,
    /// Connections whose process is already noted in the file.
    named: HashSet<u32>,
    limit: u64,
}

impl Recorder {
    /// Ends well when the sender is gone, or with the reason why it had to stop.
    fn run(mut self, receiver: &mpsc::Receiver<Waiting>) -> Result<(), String> {
        let failed = |error: io::Error| format!("The capture could not be saved: {error}");
        let mut flushed = Instant::now();
        loop {
            match receiver.recv_timeout(FLUSH) {
                Ok(packet) => self.add(&packet).map_err(failed)?,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return self.file.flush().map_err(failed),
            }
            if flushed.elapsed() > FLUSH {
                self.file.flush().map_err(failed)?;
                flushed = Instant::now();
            }
            let full = self.session.read().rows.len() >= MAX_PACKETS;
            if full || self.file.size() >= self.limit {
                self.file.flush().map_err(failed)?;
                return Err("The capture reached its size and was stopped".to_owned());
            }
        }
    }

    fn add(&mut self, packet: &Waiting) -> io::Result<()> {
        let key = (packet.source, packet.ethernet);
        let interface = match self.interfaces.get(&key) {
            Some(number) => *number,
            None => {
                let source = self.sources.iter().find(|s| s.id == packet.source);
                let name = source.map_or_else(|| "Network".to_owned(), |s| s.name.clone());
                let number = self.file.interface(&name, packet.ethernet)?;
                self.session.write().interfaces.push(name);
                self.interfaces.insert(key, number);
                number
            }
        };
        let decoded = decode(&packet.data, packet.ethernet);
        let mut stored = Stored {
            interface,
            micros: packet.micros,
            outgoing: packet.outgoing,
            ethernet: packet.ethernet,
            offset: 0,
            length: packet.data.len() as u32,
        };
        let flow = self.session.write().flow(&decoded, &stored);
        // Asked outside of the lock, because Windows takes a moment to answer.
        let mut process = None;
        if let (Some((id, new)), Some((protocol, from, to))) = (flow, decoded.ports)
            && !self.named.contains(&id)
        {
            let port = if packet.outgoing { from } else { to };
            process = self.owners.find(protocol, port);
            // One that is not found at once may appear with the next packets.
            if process.is_some() || !new {
                self.named.insert(id);
            }
        }
        let comment = process.as_ref().map(|p| format!("{PROCESS_COMMENT}{p}"));
        stored = self.file.packet(
            interface,
            packet.micros,
            packet.outgoing,
            &packet.data,
            comment.as_deref(),
        )?;
        let mut data = self.session.write();
        if let (Some((id, _)), Some(process)) = (flow, process)
            && let Some(flow) = data.flows.get_mut(id as usize)
        {
            flow.process = Some(process);
        }
        data.add(stored, decoded, flow.map(|(id, _)| id));
        data.size = self.file.size();
        Ok(())
    }
}

/// Time as part of a file name, in UTC.
pub(crate) fn file_time() -> String {
    let now = UNIX_EPOCH.elapsed().unwrap_or_default().as_secs() as i64;
    let format = time::macros::format_description!("[year][month][day]-[hour][minute][second]");
    time::OffsetDateTime::from_unix_timestamp(now)
        .ok()
        .and_then(|t| t.format(format).ok())
        .unwrap_or_else(|| now.to_string())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{
        super::decode::tests::{client_hello, tcp, udp},
        *,
    };

    fn waiting(outgoing: bool, data: Vec<u8>) -> Waiting {
        Waiting {
            source: 1,
            micros: 1_800_000_000_000_000,
            outgoing,
            ethernet: true,
            data,
        }
    }

    /// Everything but Windows' own driver.
    fn recorded(megabytes: u32, packets: Vec<Waiting>) -> (tempfile::TempDir, Captures, i64) {
        let folder = tempfile::tempdir().unwrap();
        let captures = Captures::new(folder.path().to_owned());
        let source = CaptureSource {
            id: 1,
            name: "Test adapter".into(),
        };
        let (recording, sender, writer) = captures.record(vec![source], megabytes).unwrap();
        for packet in packets {
            let _ = sender.send(packet);
        }
        drop(sender);
        writer.join().unwrap();
        (folder, captures, recording.session.id)
    }

    #[test]
    fn a_saved_capture_is_filtered_inspected_and_exported() {
        let (folder, captures, id) = recorded(
            10,
            vec![
                waiting(true, tcp(50_000, 443, 0x02, b"")),
                waiting(true, tcp(50_000, 443, 0x18, &client_hello("a.example"))),
                waiting(true, udp(50_001, 9_999, b"other")),
            ],
        );
        let list = |filter: &str| {
            let page = captures.list(id, filter, 0, 100).unwrap();
            assert_eq!((page.next, page.total), (3, 3));
            page.packets.iter().map(|p| p.index).collect::<Vec<_>>()
        };
        assert_eq!(list(""), [0, 1, 2]);
        assert_eq!(list("host:a.example"), [0, 1]);
        assert_eq!(list("protocol:tls"), [1]);
        assert_eq!(list("protocol:tcp port:443 length:>60"), [1]);
        assert_eq!(list("-protocol:tcp"), [2]);
        assert_eq!(list("connection:0 hello"), [1]);
        assert!(list("ip:192.0.2.1 direction:in").is_empty());
        assert!(captures.list(id, "prot:tcp", 0, 100).is_err());

        let detail = captures.get(id, 1).unwrap();
        assert_eq!(detail.interface, "Test adapter");
        assert_eq!(detail.layers.last().unwrap().name, "TLS");
        let flow = detail.flow.unwrap();
        assert_eq!((flow.packets, flow.server_bytes), (2, 0));
        assert_eq!(flow.server, "198.51.100.2:443");
        assert!(captures.get(id, 3).is_err());

        let target = captures.export(id, "protocol:tcp", folder.path()).unwrap();
        let mut count = 0;
        file::read(&target, |_, _, _| count += 1).unwrap();
        assert_eq!(count, 2);
        assert_eq!(captures.sessions().unwrap().len(), 1);
        captures.delete(id).unwrap();
        assert!(captures.sessions().unwrap().is_empty());
        assert!(captures.list(id, "", 0, 100).is_err());
    }

    #[test]
    fn a_capture_stops_at_its_size() {
        let packets = (0..1_100)
            .map(|_| waiting(true, udp(1, 2, &[0; 1_000])))
            .collect();
        let (_folder, captures, _) = recorded(1, packets);
        assert!(
            captures
                .status()
                .ended
                .unwrap()
                .contains("reached its size")
        );
        let size = captures.sessions().unwrap()[0].size_bytes;
        assert!((1024 * 1024..1024 * 1024 + 4_096).contains(&size), "{size}");
    }
}
