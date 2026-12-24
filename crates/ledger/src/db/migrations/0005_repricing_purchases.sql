CREATE TABLE repricing_rule (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    position INTEGER NOT NULL DEFAULT 1 CHECK(position >= 0),
    kind TEXT NOT NULL DEFAULT 'price' CHECK(kind IN ('price','floor','over_time')),
    markets TEXT NOT NULL DEFAULT 'all' CHECK(markets IN ('all','cm','ct')),
    conditions TEXT NOT NULL DEFAULT '[]',
    reference TEXT NOT NULL DEFAULT 'market' CHECK(reference IN ('market','cost','other_market','current')),
    adjust_pct_hundredths INTEGER NOT NULL DEFAULT 0,
    adjust_abs_cents INTEGER NOT NULL DEFAULT 0,
    round_to TEXT NOT NULL DEFAULT '' CHECK(round_to IN ('','0.01','0.05','0.10','0.50','1.00')),
    interval_days INTEGER NULL CHECK(interval_days IS NULL OR interval_days >= 0),
    enabled INTEGER NOT NULL DEFAULT 1 CHECK(enabled IN (0,1)),
    draft INTEGER NOT NULL DEFAULT 0 CHECK(draft IN (0,1)),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX repricing_rule_position_idx ON repricing_rule(position, id);

CREATE TABLE repricing_run (
    id INTEGER PRIMARY KEY,
    started_at TEXT NOT NULL,
    finished_at TEXT NULL,
    trigger TEXT NOT NULL DEFAULT 'manual' CHECK(trigger IN ('manual','sync','adhoc')),
    dry_run INTEGER NOT NULL DEFAULT 0 CHECK(dry_run IN (0,1)),
    changes INTEGER NOT NULL DEFAULT 0 CHECK(changes >= 0),
    raised INTEGER NOT NULL DEFAULT 0 CHECK(raised >= 0),
    lowered INTEGER NOT NULL DEFAULT 0 CHECK(lowered >= 0),
    value_delta_cents INTEGER NOT NULL DEFAULT 0,
    blocked INTEGER NOT NULL DEFAULT 0 CHECK(blocked >= 0)
);

CREATE INDEX repricing_run_started_idx ON repricing_run(started_at, id);

CREATE TABLE repricing_change (
    id INTEGER PRIMARY KEY,
    run_id INTEGER NOT NULL REFERENCES repricing_run(id) ON DELETE CASCADE,
    listing_id INTEGER NULL REFERENCES listing(id) ON DELETE SET NULL,
    market TEXT NOT NULL CHECK(market IN ('cm','ct')),
    old_price_cents INTEGER NULL,
    new_price_cents INTEGER NOT NULL,
    rule_id INTEGER NULL REFERENCES repricing_rule(id) ON DELETE SET NULL,
    floor_rule_id INTEGER NULL REFERENCES repricing_rule(id) ON DELETE SET NULL,
    blocked_by_floor INTEGER NOT NULL DEFAULT 0 CHECK(blocked_by_floor IN (0,1)),
    item_pk INTEGER NULL,
    name TEXT NOT NULL DEFAULT '',
    set_code TEXT NOT NULL DEFAULT '',
    condition TEXT NOT NULL DEFAULT '',
    language TEXT NOT NULL DEFAULT '',
    foil INTEGER NOT NULL DEFAULT 0 CHECK(foil IN (0,1)),
    rule_name TEXT NOT NULL DEFAULT '',
    floor_rule_name TEXT NOT NULL DEFAULT ''
);

CREATE INDEX repricing_change_run_idx ON repricing_change(run_id);
CREATE INDEX repricing_change_listing_idx ON repricing_change(listing_id);

CREATE TABLE purchase_attachment (
    id INTEGER PRIMARY KEY,
    lot_id INTEGER NOT NULL REFERENCES purchase_lot(id) ON DELETE CASCADE,
    file TEXT NOT NULL,
    name TEXT NOT NULL,
    uploaded_at TEXT NOT NULL
);

CREATE INDEX purchase_attachment_lot_idx ON purchase_attachment(lot_id);
