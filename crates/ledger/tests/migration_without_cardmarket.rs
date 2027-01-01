//! Migration 0009 deletes the Cardmarket history. Each test builds a database at version 8, fills it, then applies
//! the rest of the migration list.

use ledger::Db;
use rusqlite::Connection;
use rusqlite_migration::{Migrations, M};

fn migrations() -> Migrations<'static> {
    Migrations::new(vec![
        M::up(include_str!("../src/db/migrations/0001_catalog.sql")),
        M::up(include_str!("../src/db/migrations/0002_collection.sql")),
        M::up(include_str!("../src/db/migrations/0003_sync.sql")),
        M::up(include_str!("../src/db/migrations/0004_orders.sql")),
        M::up(include_str!(
            "../src/db/migrations/0005_repricing_purchases.sql"
        )),
        M::up(include_str!("../src/db/migrations/0006_scan.sql")),
        M::up(include_str!(
            "../src/db/migrations/0007_rules_without_game.sql"
        )),
        M::up(include_str!(
            "../src/db/migrations/0008_printing_prices.sql"
        )),
        M::up(include_str!(
            "../src/db/migrations/0009_without_cardmarket.sql"
        )),
    ])
}

/// A database at version 8 with one printing and one collection item (quantity 5).
fn at_v8() -> Connection {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    migrations().to_version(&mut conn, 8).unwrap();
    conn.execute_batch(
        "INSERT INTO expansion(code, name) VALUES ('a', 'A');
         INSERT INTO printing(id, expansion_code, name, number, search_text, cm_product_id)
             VALUES ('mtg:a:1', 'a', 'Bolt', '1', 'bolt', 99);
         INSERT INTO collection_item(id, printing_id, quantity, created_at, updated_at)
             VALUES (1, 'mtg:a:1', 5, 't', 't');",
    )
    .unwrap();
    conn
}

fn migrate(conn: &mut Connection) {
    migrations().to_latest(conn).unwrap();
}

fn count(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn registered_in_the_real_list() {
    let db = Db::open_in_memory().unwrap();
    let version: i64 = db
        .with(|c| Ok(c.query_row("PRAGMA user_version", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(version, 9);
}

#[test]
fn cardmarket_orders_go_stock_stays() {
    let mut conn = at_v8();
    conn.execute_batch(
        "INSERT INTO \"order\"(id, market, market_order_id, code, stock_applied, updated_at)
             VALUES (1, 'cm', 'c1', 'CM1', 1, 't'), (2, 'ct', 't1', 'CT1', 1, 't');
         INSERT INTO order_item(order_id, name) VALUES (1, 'Bolt'), (2, 'Bolt');
         INSERT INTO shipment(order_id) VALUES (1), (2);",
    )
    .unwrap();
    migrate(&mut conn);
    assert_eq!(
        count(&conn, "SELECT COUNT(*) FROM \"order\" WHERE market = 'cm'"),
        0
    );
    assert_eq!(
        count(&conn, "SELECT COUNT(*) FROM order_item WHERE order_id = 1"),
        0
    );
    assert_eq!(
        count(&conn, "SELECT COUNT(*) FROM shipment WHERE order_id = 1"),
        0
    );
    assert_eq!(
        count(
            &conn,
            "SELECT COUNT(*) FROM \"order\" WHERE id = 2 AND stock_applied = 1"
        ),
        1
    );
    assert_eq!(
        count(&conn, "SELECT COUNT(*) FROM order_item WHERE order_id = 2"),
        1
    );
    assert_eq!(
        count(&conn, "SELECT COUNT(*) FROM shipment WHERE order_id = 2"),
        1
    );
    assert_eq!(
        count(&conn, "SELECT quantity FROM collection_item WHERE id = 1"),
        5
    );
}

#[test]
fn cardmarket_listings_go_item_stays() {
    let mut conn = at_v8();
    conn.execute_batch(
        "INSERT INTO listing(item_id, market, quantity, price_cents, status, updated_at)
             VALUES (1, 'cm', 2, 100, 'published', 't'), (1, 'ct', 3, 150, 'paused', 't');",
    )
    .unwrap();
    migrate(&mut conn);
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM listing"), 1);
    assert_eq!(
        count(
            &conn,
            "SELECT COUNT(*) FROM listing WHERE market = 'ct' AND quantity = 3 AND price_cents = 150 AND status = 'paused'"
        ),
        1
    );
    assert_eq!(
        count(
            &conn,
            "SELECT COUNT(*) FROM collection_item WHERE id = 1 AND quantity = 5"
        ),
        1
    );
}

#[test]
fn cardmarket_links_and_catalog_ids_cleared() {
    let mut conn = at_v8();
    conn.execute_batch(
        "INSERT INTO market_link(printing_id, cm_product_id, ct_blueprint_id, cm_learned_at, ct_learned_at)
             VALUES ('mtg:a:1', 7, 8, 'x', 'y');
         INSERT INTO expansion_market_link(expansion_code, cm_expansion_name) VALUES ('a', 'A');",
    )
    .unwrap();
    migrate(&mut conn);
    assert_eq!(
        count(
            &conn,
            "SELECT COUNT(*) FROM market_link WHERE cm_product_id IS NULL AND cm_learned_at IS NULL \
             AND ct_blueprint_id = 8 AND ct_learned_at = 'y'"
        ),
        1
    );
    assert_eq!(
        count(
            &conn,
            "SELECT COUNT(*) FROM printing WHERE cm_product_id IS NOT NULL"
        ),
        0
    );
    assert_eq!(
        count(&conn, "SELECT COUNT(*) FROM expansion_market_link"),
        0
    );
}

#[test]
fn rules_cleaned() {
    let mut conn = at_v8();
    conn.execute_batch(
        "INSERT INTO repricing_rule(id, name, markets, reference, created_at, updated_at) VALUES
             (1, 'cm', 'cm', 'market', 't', 't'),
             (2, 'ct', 'ct', 'market', 't', 't'),
             (3, 'all', 'all', 'cost', 't', 't'),
             (4, 'other', 'all', 'other_market', 't', 't');
         INSERT INTO repricing_run(id, started_at) VALUES (1, 't');
         INSERT INTO repricing_change(run_id, market, new_price_cents, rule_id) VALUES (1, 'ct', 10, 1);",
    )
    .unwrap();
    migrate(&mut conn);
    let ids: Vec<i64> = conn
        .prepare("SELECT id FROM repricing_rule ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(ids, [2, 3]);
    assert_eq!(
        count(
            &conn,
            "SELECT COUNT(*) FROM repricing_rule WHERE markets <> 'all'"
        ),
        0
    );
    assert_eq!(
        count(
            &conn,
            "SELECT COUNT(*) FROM repricing_change WHERE rule_id IS NULL"
        ),
        1
    );
}

#[test]
fn repricing_changes_conflicts_connection() {
    let mut conn = at_v8();
    conn.execute_batch(
        "INSERT INTO repricing_run(id, started_at) VALUES (1, 't');
         INSERT INTO repricing_change(run_id, market, new_price_cents) VALUES (1, 'cm', 10), (1, 'ct', 20);
         INSERT INTO sync_conflict(market, item_id, local_value, remote_value, created_at)
             VALUES ('cm', 1, 'a', 'b', 't'), ('ct', 1, 'a', 'b', 't');",
    )
    .unwrap();
    migrate(&mut conn);
    assert_eq!(
        count(
            &conn,
            "SELECT COUNT(*) FROM repricing_change WHERE market = 'ct'"
        ),
        1
    );
    assert_eq!(
        count(
            &conn,
            "SELECT COUNT(*) FROM repricing_change WHERE market = 'cm'"
        ),
        0
    );
    assert_eq!(
        count(
            &conn,
            "SELECT COUNT(*) FROM sync_conflict WHERE market = 'ct'"
        ),
        1
    );
    assert_eq!(
        count(
            &conn,
            "SELECT COUNT(*) FROM sync_conflict WHERE market = 'cm'"
        ),
        0
    );
    assert_eq!(
        count(
            &conn,
            "SELECT COUNT(*) FROM market_connection WHERE market = 'ct'"
        ),
        1
    );
    assert_eq!(
        count(
            &conn,
            "SELECT COUNT(*) FROM market_connection WHERE market = 'cm'"
        ),
        0
    );
}

#[test]
fn saved_view_market_param_removed() {
    let mut conn = at_v8();
    let queries = [
        "market=cm&q=bolt",
        "q=bolt&market=ct&sort=name",
        "market=ct",
        "market_price=1",
        "q=bolt&market_price=1&market=cm",
        "",
    ];
    for (i, q) in queries.iter().enumerate() {
        conn.execute(
            "INSERT INTO saved_view(id, name, query, created_at) VALUES (?1, 'v', ?2, 't')",
            rusqlite::params![i as i64 + 1, q],
        )
        .unwrap();
    }
    migrate(&mut conn);
    let after: Vec<String> = conn
        .prepare("SELECT query FROM saved_view ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        after,
        [
            "q=bolt",
            "q=bolt&sort=name",
            "",
            "market_price=1",
            "q=bolt&market_price=1",
            ""
        ]
    );
}

#[test]
fn fresh_database_untouched() {
    let mut conn = at_v8();
    conn.execute_batch(
        "INSERT INTO listing(item_id, market, quantity, price_cents, status, updated_at)
             VALUES (1, 'ct', 3, 150, 'published', 't');
         INSERT INTO \"order\"(market, market_order_id, code, updated_at) VALUES ('ct', 't1', 'CT1', 't');
         INSERT INTO market_link(printing_id, ct_blueprint_id) VALUES ('mtg:a:1', 8);
         INSERT INTO repricing_rule(name, markets, created_at, updated_at) VALUES ('r', 'all', 't', 't');
         INSERT INTO saved_view(name, query, created_at) VALUES ('v', 'q=bolt&sort=name', 't');",
    )
    .unwrap();
    let dump = |c: &Connection| -> Vec<String> {
        [
            "listing",
            "\"order\"",
            "market_link",
            "repricing_rule",
            "saved_view",
            "collection_item",
            "market_connection",
        ]
        .iter()
        .map(|t| {
            let mut s = c.prepare(&format!("SELECT * FROM {t} ORDER BY 1")).unwrap();
            let n = s.column_count();
            let rows: Vec<String> = s
                .query_map([], |r| {
                    Ok((0..n)
                        .map(|i| format!("{:?}", r.get_ref(i).unwrap()))
                        .collect::<Vec<_>>()
                        .join("|"))
                })
                .unwrap()
                .map(Result::unwrap)
                .collect();
            format!("{t}: {}", rows.join("\n"))
        })
        .collect()
    };
    // market_connection keeps only 'ct' (the seeded 'cm' row is history), so compare against that expectation
    conn.execute("DELETE FROM market_connection WHERE market = 'cm'", [])
        .unwrap();
    let before = dump(&conn);
    migrate(&mut conn);
    assert_eq!(dump(&conn), before);
}

#[test]
fn both_markets_conditions_are_cleaned_from_the_rules() {
    let mut conn = at_v8();
    let rules = [
        // falsy eq: always held, dropped; the other condition survives
        (
            "false",
            r#"[{"field":"both_markets","op":"eq","value":false},{"field":"foil","op":"eq","value":true}]"#,
        ),
        ("zero", r#"[{"field":"both_markets","op":"eq","value":0}]"#),
        (
            "empty",
            r#"[{"field":"both_markets","op":"eq","value":""}]"#,
        ),
        // truthy: never held, the rule goes
        (
            "true",
            r#"[{"field":"foil","op":"eq","value":true},{"field":"both_markets","op":"eq","value":true}]"#,
        ),
        ("one", r#"[{"field":"both_markets","op":"eq","value":1}]"#),
        (
            "text",
            r#"[{"field":"both_markets","op":"eq","value":"false"}]"#,
        ),
        // untouched
        ("plain", r#"[{"field":"foil","op":"eq","value":true}]"#),
    ];
    for (name, conditions) in rules {
        conn.execute(
            "INSERT INTO repricing_rule(name, conditions, created_at, updated_at) VALUES (?1, ?2, 't', 't')",
            rusqlite::params![name, conditions],
        )
        .unwrap();
    }
    conn.execute(
        "INSERT INTO repricing_run(started_at, trigger) VALUES ('t', 'manual')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO repricing_change(run_id, market, new_price_cents, rule_id, rule_name) \
         VALUES (1, 'ct', 100, (SELECT id FROM repricing_rule WHERE name = 'true'), 'true')",
        [],
    )
    .unwrap();
    migrate(&mut conn);
    let mut s = conn
        .prepare("SELECT name, conditions FROM repricing_rule ORDER BY id")
        .unwrap();
    let left: Vec<(String, String)> = s
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(
        left,
        vec![
            (
                "false".into(),
                r#"[{"field":"foil","op":"eq","value":true}]"#.into()
            ),
            ("zero".into(), "[]".into()),
            ("empty".into(), "[]".into()),
            (
                "plain".into(),
                r#"[{"field":"foil","op":"eq","value":true}]"#.into()
            ),
        ]
    );
    // the deleted rule's history row keeps its price
    assert_eq!(
        count(
            &conn,
            "SELECT COUNT(*) FROM repricing_change WHERE rule_id IS NULL AND new_price_cents = 100"
        ),
        1
    );
}

#[test]
fn run_totals_lose_the_cardmarket_changes() {
    let mut conn = at_v8();
    conn.execute_batch(
        "INSERT INTO collection_item(id, printing_id, quantity, created_at, updated_at)
             VALUES (2, 'mtg:a:1', 1, 't', 't');
         INSERT INTO listing(id, item_id, market, quantity, price_cents, status, updated_at)
             VALUES (1, 1, 'cm', 2, 150, 'published', 't'), (2, 2, 'ct', 3, 150, 'published', 't');
         INSERT INTO repricing_run(id, started_at, changes, raised, lowered, value_delta_cents, blocked) VALUES
             (1, 't', 2, 1, 1, -50, 1), (2, 't', 1, 1, 0, 100, 2), (3, 't', 1, 0, 1, -150, 3);
         INSERT INTO repricing_change(run_id, listing_id, market, old_price_cents, new_price_cents, blocked_by_floor)
             VALUES (1, 1, 'cm', 100, 150, 0), (1, 2, 'ct', 200, 150, 1),
                    (2, 1, 'cm', 100, 150, 1),
                    (3, 2, 'ct', 200, 150, 0);",
    )
    .unwrap();
    migrate(&mut conn);
    let totals = |id: i64| -> (i64, i64, i64, i64, i64) {
        conn.query_row(
            "SELECT changes, raised, lowered, value_delta_cents, blocked FROM repricing_run WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap()
    };
    // the mixed run keeps what the CardTrader change alone made
    assert_eq!(totals(1), (1, 0, 1, -150, 1));
    // the Cardmarket-only run stays, all zeros
    assert_eq!(totals(2), (0, 0, 0, 0, 0));
    // the CardTrader-only run is untouched
    assert_eq!(totals(3), (1, 0, 1, -150, 3));
}
