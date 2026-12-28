-- Sessions of the HTTP proxy that the user started. Retention removes them like events.
CREATE TABLE http_sessions (
    id INTEGER PRIMARY KEY, -- When it started.
    ended_at INTEGER
) STRICT;

CREATE TABLE http_exchanges (
    session_id INTEGER NOT NULL REFERENCES http_sessions (id) ON DELETE CASCADE,
    id INTEGER NOT NULL,
    details TEXT NOT NULL CHECK (json_valid(details)),
    -- As transferred, up to a size. Whether something is missing is in the details.
    request_body BLOB NOT NULL,
    response_body BLOB NOT NULL,
    PRIMARY KEY (session_id, id)
) STRICT;

CREATE TABLE http_rules (
    position INTEGER PRIMARY KEY,
    rule TEXT NOT NULL CHECK (json_valid(rule))
) STRICT;
