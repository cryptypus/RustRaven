-- Times are UTC microseconds since 1970 unless the column name says otherwise.

-- AUTOINCREMENT: ids are never reused, so a reference to an event that retention
-- deleted cannot silently point at a newer one.
CREATE TABLE events (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    kind             TEXT    NOT NULL,
    severity         INTEGER NOT NULL CHECK (severity BETWEEN 0 AND 4),
    collector        TEXT    NOT NULL,
    provider         TEXT    NOT NULL,
    event_id         INTEGER NOT NULL,
    occurred_at      INTEGER NOT NULL,
    recorded_at      INTEGER NOT NULL,
    pid              INTEGER,
    -- Raw FILETIME, stored bit for bit.
    process_filetime INTEGER,
    summary          TEXT    NOT NULL,
    normalized       TEXT    NOT NULL CHECK (json_valid(normalized)),
    raw              TEXT,
    dedup_key        TEXT,
    CHECK (process_filetime IS NULL OR pid IS NOT NULL)
) STRICT;

CREATE UNIQUE INDEX events_dedup ON events (collector, dedup_key) WHERE dedup_key IS NOT NULL;
CREATE INDEX events_time ON events (occurred_at, id);
CREATE INDEX events_kind ON events (kind, occurred_at, id);
CREATE INDEX events_pid ON events (pid, occurred_at, id) WHERE pid IS NOT NULL;

-- Events that were observed but could not be stored.
CREATE TABLE collection_gaps (
    id          INTEGER PRIMARY KEY,
    collector   TEXT    NOT NULL,
    started_at  INTEGER NOT NULL,
    ended_at    INTEGER NOT NULL,
    lost_events INTEGER NOT NULL CHECK (lost_events > 0),
    CHECK (ended_at >= started_at)
) STRICT;

CREATE INDEX collection_gaps_time ON collection_gaps (started_at);

-- What retention removed, and when.
CREATE TABLE retention_runs (
    id             INTEGER PRIMARY KEY,
    ran_at         INTEGER NOT NULL,
    cutoff         INTEGER NOT NULL,
    deleted_events INTEGER NOT NULL
) STRICT;
