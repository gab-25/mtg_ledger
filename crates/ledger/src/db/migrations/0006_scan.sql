CREATE TABLE scan_session (
    id INTEGER PRIMARY KEY,
    uuid TEXT NOT NULL UNIQUE,
    expansion_id TEXT NULL REFERENCES expansion(code) ON DELETE SET NULL,
    default_condition TEXT NOT NULL DEFAULT 'NM' CHECK(default_condition IN ('M','NM','EX','GD','LP','PL','PO')),
    default_language TEXT NOT NULL DEFAULT 'EN' CHECK(default_language IN ('EN','IT','DE','FR','ES','PT','JP','KO','ZHS','RU')),
    lot_id INTEGER NULL REFERENCES purchase_lot(id) ON DELETE SET NULL,
    status TEXT NOT NULL DEFAULT 'open' CHECK(status IN ('open','saved')),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX scan_session_created_idx ON scan_session(created_at, id);
CREATE INDEX scan_session_expansion_idx ON scan_session(expansion_id);
CREATE INDEX scan_session_lot_idx ON scan_session(lot_id);

CREATE TABLE scan_line (
    id INTEGER PRIMARY KEY,
    uuid TEXT NOT NULL UNIQUE,
    session_id INTEGER NOT NULL REFERENCES scan_session(id) ON DELETE CASCADE,
    printing_id TEXT NULL REFERENCES printing(id) ON DELETE RESTRICT,
    language TEXT NOT NULL DEFAULT '' CHECK(language IN ('','EN','IT','DE','FR','ES','PT','JP','KO','ZHS','RU')),
    foil INTEGER NOT NULL DEFAULT 0 CHECK(foil IN (0,1)),
    condition TEXT NOT NULL CHECK(condition IN ('M','NM','EX','GD','LP','PL','PO')),
    quantity INTEGER NOT NULL DEFAULT 1 CHECK(quantity >= 0),
    needs_confirmation INTEGER NOT NULL DEFAULT 0 CHECK(needs_confirmation IN (0,1)),
    candidates TEXT NOT NULL DEFAULT '[]',
    read_name TEXT NOT NULL DEFAULT '',
    frame BLOB NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX scan_line_session_idx ON scan_line(session_id, updated_at, id);
CREATE INDEX scan_line_printing_idx ON scan_line(printing_id);

CREATE TABLE scan_capture (
    id INTEGER PRIMARY KEY,
    session_id INTEGER NOT NULL REFERENCES scan_session(id) ON DELETE CASCADE,
    capture_id TEXT NOT NULL,
    line_id INTEGER NULL REFERENCES scan_line(id) ON DELETE SET NULL,
    done INTEGER NOT NULL DEFAULT 0 CHECK(done IN (0,1)),
    created_at TEXT NOT NULL,
    UNIQUE(session_id, capture_id)
);

CREATE INDEX scan_capture_line_idx ON scan_capture(line_id);

DROP VIEW printing_in_use;
CREATE VIEW printing_in_use(printing_id) AS
    SELECT printing_id FROM collection_item
    UNION
    SELECT printing_id FROM scan_line WHERE printing_id IS NOT NULL;
