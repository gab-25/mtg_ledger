CREATE TABLE market_connection (
    market TEXT PRIMARY KEY CHECK(market IN ('cm','ct')),
    handle TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'never' CHECK(status IN ('ok','error','never','off')),
    last_sync TEXT NULL,
    last_error TEXT NOT NULL DEFAULT '',
    orders_synced_at TEXT NULL,
    created_at TEXT NOT NULL
);

INSERT INTO market_connection(market, created_at)
VALUES ('cm', strftime('%Y-%m-%dT%H:%M:%SZ','now')),
       ('ct', strftime('%Y-%m-%dT%H:%M:%SZ','now'));

CREATE TABLE sync_conflict (
    id INTEGER PRIMARY KEY,
    market TEXT NOT NULL DEFAULT 'ct' CHECK(market IN ('cm','ct')),
    item_id INTEGER NOT NULL REFERENCES collection_item(id) ON DELETE CASCADE,
    field TEXT NOT NULL DEFAULT '',
    local_value TEXT NOT NULL,
    remote_value TEXT NOT NULL,
    -- numeric remote value applied on "keep remote": cents for a price, units for a quantity
    remote_amount INTEGER NULL,
    resolution TEXT NOT NULL DEFAULT 'open' CHECK(resolution IN ('open','ledger','remote')),
    created_at TEXT NOT NULL
);

CREATE INDEX sync_conflict_item_idx ON sync_conflict(item_id);

CREATE TABLE sync_log (
    id INTEGER PRIMARY KEY,
    created_at TEXT NOT NULL,
    level TEXT NOT NULL DEFAULT 'ok' CHECK(level IN ('ok','warn','error')),
    message TEXT NOT NULL
);

CREATE TABLE market_link (
    id INTEGER PRIMARY KEY,
    printing_id TEXT NOT NULL UNIQUE REFERENCES printing(id) ON DELETE CASCADE,
    cm_product_id INTEGER NULL CHECK(cm_product_id IS NULL OR cm_product_id >= 0),
    ct_blueprint_id INTEGER NULL CHECK(ct_blueprint_id IS NULL OR ct_blueprint_id >= 0),
    cm_learned_at TEXT NULL,
    ct_learned_at TEXT NULL
);

CREATE INDEX market_link_cm_product_idx ON market_link(cm_product_id);
CREATE UNIQUE INDEX market_link_ct_blueprint_uq ON market_link(ct_blueprint_id) WHERE ct_blueprint_id IS NOT NULL;

CREATE TABLE expansion_market_link (
    id INTEGER PRIMARY KEY,
    expansion_code TEXT NOT NULL UNIQUE REFERENCES expansion(code) ON DELETE CASCADE,
    cm_expansion_name TEXT NOT NULL DEFAULT '',
    learned_at TEXT NULL
);
