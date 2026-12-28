# Database

SQLite in WAL mode. Migrations are in `crates/rustraven-storage/migrations` and run at startup. Never edit a migration that has shipped: SQLx stores its checksum and will refuse to open the database.

Times are UTC microseconds since 1970 unless a column name says otherwise.

## Tables today

**`events`** holds one row per observation.
- `normalized` is RustRaven's interpretation as JSON; `raw` is the provider's original record.
- `pid` with `process_filetime` identifies a process instance. `process_filetime` is the raw Windows creation time.
- `dedup_key` is unique across all collectors, so a process start that two sources report, or a log record that is read twice, is stored once.
- Ids are never reused after deletion.

**`collection_gaps`** records events that were observed but could not be stored: which collector, how many, and between which times.

**`retention_runs`** records what automatic deletion removed.

**`workspaces`** holds saved window layouts as JSON. The interface owns the structure and checks it when loading. Names are unique regardless of case.

**`bookmarks`** remembers how far each source was read, so a restart neither repeats nor skips records. A position is written after the events before it.

**`processes`** has one row for each process instance seen, including ended ones.

**`event_entities`** links events to the processes, files, addresses, services, registry keys and users they are about. **`events_text`** is the word index for searching. It keeps no copy of the text.

**`alerts`**, **`alert_events`**, **`alert_entities`** hold findings with everything that caused them. Retention keeps their events.

**`rules`**, **`rule_versions`**, **`rule_switches`** hold only what the user wrote or changed. Built-in rules are part of the program.

**`investigations`**, **`investigation_notes`**, **`evidence`**, **`investigation_exports`**: evidence is a copy with its SHA-256. A trigger refuses every change to it, and the checksum is compared whenever it is read.

**`saved_searches`**, **`indicator_lists`**, **`extension_approvals`**: what the names say. An approval stores the checksum of the extension's content.

**`http_sessions`**, **`http_exchanges`**, **`http_rules`** belong to the HTTP proxy. Up to 2 MB of each body are kept as they were transferred. Retention deletes sessions like events. Packet captures are files, not rows: see [TRAFFIC.md](TRAFFIC.md).

Settings are in `config.toml`, not here.

## Updates

Before a new version changes an existing database, it is copied to `rustraven.db.before-update`. If the copy fails, for example because the disk is full, the update does not start. Only the latest copy is kept. It is never deleted automatically, so events in it outlive the retention period until you delete it.

## Writing

All events pass through a bounded queue to one writer task. `submit` waits for space. `try_submit` never waits; if the queue is full the event is lost and a gap is stored. A failed batch is kept and retried. At shutdown the queue is written before the database closes, and anything that cannot be written is reported.

The database can lose the most recent transactions in a power cut. It will not be corrupted by one.

## Reading

Pages are read newest first and continue from the last event's `(occurred_at, id)`, so new events do not shift or repeat rows. The largest page is 1,000 events.

## Measured

200,000 synthetic events of about 500 bytes, release build, one development machine in normal use, 2026-12-29:

| Operation | Result |
|---|---|
| Write through the queue, with the word index | 9,700 events per second |
| Newest page of 100 | 1.2 ms |
| Page filtered to a severity that is 1 in 10,000 | 0.4 ms |
| Numbers for the status | 3.8 ms, with a file of 120 MB |

Repeat with:

```powershell
cargo test --release -p rustraven-storage --test throughput -- --ignored --nocapture
```
