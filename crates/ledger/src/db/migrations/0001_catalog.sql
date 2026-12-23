CREATE TABLE expansion (
    code TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    released_at TEXT NULL
);

CREATE TABLE printing (
    id TEXT PRIMARY KEY,
    expansion_code TEXT NOT NULL REFERENCES expansion(code),
    kind TEXT NOT NULL DEFAULT 'card' CHECK(kind IN ('card','sealed')),
    name TEXT NOT NULL,
    search_text TEXT NOT NULL,
    number TEXT NOT NULL DEFAULT '',
    number_key TEXT NOT NULL DEFAULT '',
    variant TEXT NOT NULL DEFAULT '',
    rarity TEXT NOT NULL DEFAULT '',
    finishes TEXT NOT NULL DEFAULT '[]',
    category TEXT NOT NULL DEFAULT '',
    image_url TEXT NOT NULL DEFAULT '',
    image_large_url TEXT NOT NULL DEFAULT '',
    in_catalog INTEGER NOT NULL DEFAULT 1,
    cm_product_id INTEGER NULL,
    ct_blueprint_id INTEGER NULL
);

CREATE INDEX printing_name_idx ON printing(name);
CREATE INDEX printing_search_text_idx ON printing(search_text);
CREATE INDEX printing_expansion_number_idx ON printing(expansion_code, number_key);
CREATE INDEX printing_ct_blueprint_idx ON printing(ct_blueprint_id);

CREATE TABLE catalog_state (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    scryfall_updated_at TEXT NULL,
    imported_at TEXT NULL,
    last_report TEXT NOT NULL DEFAULT '[]'
);

INSERT INTO catalog_state(id) VALUES (1);

-- Redefined by later plans as the union of all printing usages.
CREATE VIEW printing_in_use(printing_id) AS SELECT NULL WHERE 0;
