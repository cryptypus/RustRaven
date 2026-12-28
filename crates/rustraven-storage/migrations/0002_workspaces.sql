-- Saved window layouts. The layout's structure belongs to the interface, which checks
-- it when loading.
CREATE TABLE workspaces (
    id           INTEGER PRIMARY KEY,
    name         TEXT    NOT NULL UNIQUE COLLATE NOCASE,
    -- NULL until the interface saves a layout, meaning the default one.
    layout       TEXT    CHECK (json_valid(layout)),
    last_used_at INTEGER NOT NULL
) STRICT;
