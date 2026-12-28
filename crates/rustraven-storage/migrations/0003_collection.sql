-- How far each collector has read its source.
CREATE TABLE bookmarks (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
) STRICT, WITHOUT ROWID;

-- Finds rare severe events without reading all others. Partial indexes are used only for
-- the same condition, so there is one for each level that is filtered by.
CREATE INDEX events_medium ON events (occurred_at, id) WHERE severity >= 2;
CREATE INDEX events_high ON events (occurred_at, id) WHERE severity >= 3;
CREATE INDEX events_critical ON events (occurred_at, id) WHERE severity >= 4;

-- Two collectors can report the same thing, such as the start of a process. It is stored
-- once, so the key alone decides.
DROP INDEX events_dedup;
CREATE UNIQUE INDEX events_dedup ON events (dedup_key) WHERE dedup_key IS NOT NULL;
