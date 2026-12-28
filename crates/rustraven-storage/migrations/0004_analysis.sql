-- Words of events, for searching. Holds no copy of the text itself.
CREATE VIRTUAL TABLE events_text USING fts5 (words, content = '', contentless_delete = 1);

-- What each event is about, to find all events of a process, file or address.
CREATE TABLE event_entities (
    kind     TEXT    NOT NULL,
    entity   TEXT    NOT NULL,
    event_id INTEGER NOT NULL REFERENCES events (id) ON DELETE CASCADE,
    PRIMARY KEY (kind, entity, event_id)
) STRICT, WITHOUT ROWID;

CREATE INDEX event_entities_event ON event_entities (event_id);

CREATE TRIGGER events_deleted AFTER DELETE ON events BEGIN
    DELETE FROM events_text WHERE rowid = old.id;
END;

-- Every process seen, including those that have ended.
CREATE TABLE processes (
    pid             INTEGER NOT NULL,
    -- Raw FILETIME, stored bit for bit. Together with the PID it names one process.
    filetime        INTEGER NOT NULL,
    name            TEXT    NOT NULL,
    path            TEXT,
    command_line    TEXT,
    user            TEXT,
    parent_pid      INTEGER,
    -- Known only when the parent was verified.
    parent_filetime INTEGER,
    parent_name     TEXT,
    started_at      INTEGER NOT NULL,
    -- NULL while running, or when RustRaven was closed when it ended.
    ended_at        INTEGER,
    last_seen_at    INTEGER NOT NULL,
    PRIMARY KEY (pid, filetime)
) STRICT, WITHOUT ROWID;

CREATE INDEX processes_started ON processes (started_at);
CREATE INDEX processes_parent ON processes (parent_pid, parent_filetime);

CREATE TABLE alerts (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    rule_id      TEXT    NOT NULL,
    rule_name    TEXT    NOT NULL,
    severity     INTEGER NOT NULL CHECK (severity BETWEEN 0 AND 4),
    confidence   INTEGER NOT NULL CHECK (confidence BETWEEN 0 AND 100),
    status       TEXT    NOT NULL CHECK (status IN ('new', 'investigating', 'false_positive', 'closed')),
    summary      TEXT    NOT NULL,
    occurred_at  INTEGER NOT NULL,
    created_at   INTEGER NOT NULL,
    -- The complete explanation, as the detection engine gave it.
    finding      TEXT    NOT NULL CHECK (json_valid(finding)),
    -- The rule and its events, so that the same events never raise the same alert twice.
    identity     TEXT    NOT NULL UNIQUE
) STRICT;

CREATE INDEX alerts_time ON alerts (occurred_at, id);
CREATE INDEX alerts_rule ON alerts (rule_id, occurred_at);

-- Retention keeps events that are listed here.
CREATE TABLE alert_events (
    alert_id INTEGER NOT NULL REFERENCES alerts (id) ON DELETE CASCADE,
    event_id INTEGER NOT NULL,
    PRIMARY KEY (alert_id, event_id)
) STRICT, WITHOUT ROWID;

CREATE INDEX alert_events_event ON alert_events (event_id);

CREATE TABLE alert_entities (
    kind     TEXT    NOT NULL,
    entity   TEXT    NOT NULL,
    alert_id INTEGER NOT NULL REFERENCES alerts (id) ON DELETE CASCADE,
    PRIMARY KEY (kind, entity, alert_id)
) STRICT, WITHOUT ROWID;

-- Rules written or changed by the user. Built-in rules are part of the program.
CREATE TABLE rules (
    rule_id  TEXT PRIMARY KEY,
    source   TEXT NOT NULL,
    saved_at INTEGER NOT NULL
) STRICT;

CREATE TABLE rule_versions (
    id       INTEGER PRIMARY KEY,
    rule_id  TEXT    NOT NULL,
    source   TEXT    NOT NULL,
    saved_at INTEGER NOT NULL
) STRICT;

CREATE INDEX rule_versions_rule ON rule_versions (rule_id, id);

-- Only rules whose setting differs from the rule's own `enabled`.
CREATE TABLE rule_switches (
    rule_id TEXT PRIMARY KEY,
    enabled INTEGER NOT NULL CHECK (enabled IN (0, 1))
) STRICT;

CREATE TABLE investigations (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    name        TEXT    NOT NULL,
    description TEXT    NOT NULL DEFAULT '',
    status      TEXT    NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'closed')),
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
) STRICT;

CREATE TABLE investigation_notes (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    investigation_id INTEGER NOT NULL REFERENCES investigations (id) ON DELETE CASCADE,
    text             TEXT    NOT NULL,
    created_at       INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL
) STRICT;

CREATE INDEX investigation_notes_owner ON investigation_notes (investigation_id);

-- Copies of what was collected, so that retention or later changes cannot affect them.
CREATE TABLE evidence (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    investigation_id INTEGER NOT NULL REFERENCES investigations (id) ON DELETE CASCADE,
    kind             TEXT    NOT NULL,
    title            TEXT    NOT NULL,
    source           TEXT    NOT NULL,
    occurred_at      INTEGER,
    collected_at     INTEGER NOT NULL,
    content          TEXT    NOT NULL CHECK (json_valid(content)),
    -- Of the text in `content`.
    sha256           TEXT    NOT NULL,
    UNIQUE (investigation_id, sha256)
) STRICT;

-- Evidence can be removed together with its investigation or by itself, never changed.
CREATE TRIGGER evidence_unchangeable BEFORE UPDATE ON evidence BEGIN
    SELECT RAISE (ABORT, 'evidence cannot be changed');
END;

CREATE TABLE investigation_exports (
    id               INTEGER PRIMARY KEY,
    investigation_id INTEGER NOT NULL REFERENCES investigations (id) ON DELETE CASCADE,
    folder           TEXT    NOT NULL,
    manifest_sha256  TEXT    NOT NULL,
    exported_at      INTEGER NOT NULL
) STRICT;

CREATE TABLE saved_searches (
    name  TEXT PRIMARY KEY COLLATE NOCASE,
    query TEXT NOT NULL
) STRICT;

-- Indicator lists that the user imported or agreed to download, as received.
CREATE TABLE indicator_lists (
    name        TEXT PRIMARY KEY COLLATE NOCASE,
    -- Where it was downloaded from. NULL for imported files.
    address     TEXT,
    content     TEXT    NOT NULL,
    received_at INTEGER NOT NULL
) STRICT;

-- Extensions whose exact content and permissions the user approved.
CREATE TABLE extension_approvals (
    extension_id TEXT PRIMARY KEY,
    sha256       TEXT    NOT NULL,
    approved_at  INTEGER NOT NULL
) STRICT;
