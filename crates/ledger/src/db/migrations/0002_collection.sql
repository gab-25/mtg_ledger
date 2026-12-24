CREATE TABLE purchase_lot (
    id INTEGER PRIMARY KEY,
    number INTEGER NOT NULL CHECK(number >= 0) UNIQUE,
    code TEXT NOT NULL UNIQUE,
    type TEXT NOT NULL DEFAULT 'collection' CHECK(type IN ('collection','buylist','restock','trade_in')),
    seller TEXT NOT NULL DEFAULT '',
    "where" TEXT NOT NULL DEFAULT '',
    cards_estimate INTEGER NULL CHECK(cards_estimate IS NULL OR cards_estimate >= 0),
    price_paid_cents INTEGER NOT NULL DEFAULT 0,
    paid_by TEXT NOT NULL DEFAULT 'cash' CHECK(paid_by IN ('cash','bank_transfer','paypal','card','store_credit','other')),
    bought_on TEXT NOT NULL,
    next_step TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'in_post' CHECK(status IN ('in_post','received','grading','listing','done')),
    notes TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL
);

CREATE TABLE collection_item (
    id INTEGER PRIMARY KEY,
    printing_id TEXT NOT NULL REFERENCES printing(id),
    condition TEXT NOT NULL DEFAULT 'NM' CHECK(condition IN ('M','NM','EX','GD','LP','PL','PO')),
    language TEXT NOT NULL DEFAULT 'EN' CHECK(language IN ('EN','IT','DE','FR','ES','PT','JP','KO','ZHS','RU')),
    foil INTEGER NOT NULL DEFAULT 0 CHECK(foil IN (0,1)),
    quantity INTEGER NOT NULL DEFAULT 1 CHECK(quantity >= 0),
    cost_cents INTEGER NULL,
    location TEXT NOT NULL DEFAULT '',
    lot_id INTEGER NULL REFERENCES purchase_lot(id) ON DELETE SET NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX collection_item_printing_idx ON collection_item(printing_id);
CREATE INDEX collection_item_lot_idx ON collection_item(lot_id);
CREATE INDEX collection_item_location_idx ON collection_item(location);

CREATE TABLE listing (
    id INTEGER PRIMARY KEY,
    item_id INTEGER NOT NULL REFERENCES collection_item(id) ON DELETE CASCADE,
    market TEXT NOT NULL DEFAULT 'ct' CHECK(market IN ('cm','ct')),
    market_listing_id TEXT NOT NULL DEFAULT '',
    quantity INTEGER NOT NULL DEFAULT 1 CHECK(quantity >= 0),
    price_cents INTEGER NULL,
    market_price_cents INTEGER NULL,
    market_offers INTEGER NULL CHECK(market_offers IS NULL OR market_offers >= 0),
    market_price_at TEXT NULL,
    market_issue TEXT NOT NULL DEFAULT '',
    market_issue_candidates TEXT NOT NULL DEFAULT '[]',
    market_issue_at TEXT NULL,
    status TEXT NOT NULL DEFAULT 'to_publish' CHECK(status IN ('published','to_publish','paused','error','sold')),
    error_message TEXT NOT NULL DEFAULT '',
    listed_at TEXT NULL,
    pending_delete INTEGER NOT NULL DEFAULT 0 CHECK(pending_delete IN (0,1)),
    sold_at TEXT NULL,
    last_step_at TEXT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE(item_id, market)
);

CREATE INDEX listing_market_listing_idx ON listing(market_listing_id);

CREATE TABLE saved_view (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    query TEXT NOT NULL DEFAULT '',
    position INTEGER NOT NULL DEFAULT 1 CHECK(position >= 0),
    created_at TEXT NOT NULL
);

CREATE TABLE location (
    id INTEGER PRIMARY KEY,
    code TEXT NOT NULL UNIQUE,
    capacity INTEGER NULL CHECK(capacity IS NULL OR capacity >= 0),
    note TEXT NOT NULL DEFAULT ''
);

CREATE TABLE settings (
    id INTEGER PRIMARY KEY CHECK(id = 1),
    first_name TEXT NOT NULL DEFAULT '',
    last_name TEXT NOT NULL DEFAULT '',
    email TEXT NOT NULL DEFAULT '',
    shop_name TEXT NOT NULL DEFAULT '',
    auto_import_orders INTEGER NOT NULL DEFAULT 1 CHECK(auto_import_orders IN (0,1)),
    push_prices INTEGER NOT NULL DEFAULT 1 CHECK(push_prices IN (0,1)),
    hold_below_cost INTEGER NOT NULL DEFAULT 0 CHECK(hold_below_cost IN (0,1)),
    default_condition TEXT NOT NULL DEFAULT 'NM',
    price_rounding TEXT NOT NULL DEFAULT ''
);

INSERT INTO settings(id) VALUES (1);

DROP VIEW printing_in_use;
CREATE VIEW printing_in_use(printing_id) AS SELECT DISTINCT printing_id FROM collection_item;
