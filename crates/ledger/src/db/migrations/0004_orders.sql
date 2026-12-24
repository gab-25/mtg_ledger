-- state is not constrained: markets can report states the app does not know (state_label falls back)
CREATE TABLE "order" (
    id INTEGER PRIMARY KEY,
    market TEXT NOT NULL DEFAULT 'ct' CHECK(market IN ('cm','ct')),
    market_order_id TEXT NOT NULL,
    code TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'paid',
    via_cardtrader_zero INTEGER NOT NULL DEFAULT 0 CHECK(via_cardtrader_zero IN (0,1)),
    buyer_username TEXT NOT NULL DEFAULT '',
    buyer_name TEXT NOT NULL DEFAULT '',
    buyer_email TEXT NOT NULL DEFAULT '',
    buyer_phone TEXT NOT NULL DEFAULT '',
    ship_name TEXT NOT NULL DEFAULT '',
    ship_street TEXT NOT NULL DEFAULT '',
    ship_zip TEXT NOT NULL DEFAULT '',
    ship_city TEXT NOT NULL DEFAULT '',
    ship_province TEXT NOT NULL DEFAULT '',
    ship_country TEXT NOT NULL DEFAULT '',
    ship_country_code TEXT NOT NULL DEFAULT '',
    ship_note TEXT NOT NULL DEFAULT '',
    shipping_method TEXT NOT NULL DEFAULT '',
    tracked INTEGER NOT NULL DEFAULT 0 CHECK(tracked IN (0,1)),
    tracking_code TEXT NOT NULL DEFAULT '',
    max_shipping_days INTEGER NULL CHECK(max_shipping_days IS NULL OR max_shipping_days >= 0),
    packing_number INTEGER NULL CHECK(packing_number IS NULL OR packing_number >= 0),
    size INTEGER NOT NULL DEFAULT 0 CHECK(size >= 0),
    items_total_cents INTEGER NULL,
    shipping_cost_cents INTEGER NULL,
    market_fee_cents INTEGER NULL,
    total_cents INTEGER NULL,
    net_cents INTEGER NULL,
    currency TEXT NOT NULL DEFAULT '',
    paid_at TEXT NULL,
    sent_at TEXT NULL,
    created_at TEXT NULL,
    stock_applied INTEGER NOT NULL DEFAULT 0 CHECK(stock_applied IN (0,1)),
    packed_at TEXT NULL,
    issue_note TEXT NOT NULL DEFAULT '',
    issue_at TEXT NULL,
    raw TEXT NOT NULL DEFAULT '{}',
    updated_at TEXT NOT NULL,
    UNIQUE(market, market_order_id)
);

CREATE INDEX order_state_idx ON "order"(state);
CREATE INDEX order_paid_at_idx ON "order"(paid_at);

CREATE TABLE order_item (
    id INTEGER PRIMARY KEY,
    order_id INTEGER NOT NULL REFERENCES "order"(id) ON DELETE CASCADE,
    market_item_id TEXT NOT NULL DEFAULT '',
    market_listing_id TEXT NOT NULL DEFAULT '',
    listing_id INTEGER NULL REFERENCES listing(id) ON DELETE SET NULL,
    name TEXT NOT NULL,
    expansion TEXT NOT NULL DEFAULT '',
    quantity INTEGER NOT NULL DEFAULT 1 CHECK(quantity >= 0),
    price_cents INTEGER NULL,
    condition TEXT NOT NULL DEFAULT '',
    language TEXT NOT NULL DEFAULT '',
    foil INTEGER NOT NULL DEFAULT 0 CHECK(foil IN (0,1)),
    picked INTEGER NOT NULL DEFAULT 0 CHECK(picked IN (0,1))
);

CREATE INDEX order_item_order_idx ON order_item(order_id);
CREATE INDEX order_item_listing_idx ON order_item(listing_id);
CREATE UNIQUE INDEX order_item_market_item_uq ON order_item(order_id, market_item_id) WHERE market_item_id <> '';

CREATE TABLE shipment (
    id INTEGER PRIMARY KEY,
    order_id INTEGER NOT NULL UNIQUE REFERENCES "order"(id) ON DELETE CASCADE,
    carrier TEXT NOT NULL DEFAULT '',
    tracking_code TEXT NOT NULL DEFAULT '',
    shipped_at TEXT NULL,
    expected_by TEXT NULL,
    delivered_at TEXT NULL,
    returned_at TEXT NULL,
    postage_cost_cents INTEGER NULL,
    note TEXT NOT NULL DEFAULT ''
);
