use ledger::Db;

fn tables(db: &Db) -> Vec<String> {
    db.with(|c| {
        let mut s = c.prepare("SELECT name FROM sqlite_master WHERE type='table'")?;
        let v = s
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(v)
    })
    .unwrap()
}

fn add_order(c: &rusqlite::Connection, market: &str, id: &str) -> rusqlite::Result<usize> {
    c.execute(
        "INSERT INTO \"order\"(market, market_order_id, code, updated_at) VALUES (?1, ?2, 'X', 't')",
        [market, id],
    )
}

#[test]
fn migration_creates_order_tables() {
    let db = Db::open_in_memory().unwrap();
    let t = tables(&db);
    for name in ["order", "order_item", "shipment"] {
        assert!(t.contains(&name.to_string()), "missing {name}");
    }
    db.with(|c| {
        add_order(c, "ct", "1")?;
        let (state, raw, applied): (String, String, i64) =
            c.query_row("SELECT state, raw, stock_applied FROM \"order\"", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?;
        assert_eq!((state.as_str(), raw.as_str(), applied), ("paid", "{}", 0));
        // one shipment per order, removed with the order
        c.execute("INSERT INTO shipment(order_id) VALUES (1)", [])?;
        assert!(c
            .execute("INSERT INTO shipment(order_id) VALUES (1)", [])
            .is_err());
        c.execute("DELETE FROM \"order\"", [])?;
        let n: i64 = c.query_row("SELECT COUNT(*) FROM shipment", [], |r| r.get(0))?;
        assert_eq!(n, 0);
        Ok(())
    })
    .unwrap();
}

#[test]
fn order_is_unique_per_market_id() {
    let db = Db::open_in_memory().unwrap();
    db.with(|c| {
        add_order(c, "ct", "1")?;
        assert!(add_order(c, "ct", "1").is_err());
        add_order(c, "cm", "1")?;
        assert!(add_order(c, "xx", "2").is_err());
        Ok(())
    })
    .unwrap();
}

#[test]
fn deleting_a_listing_keeps_the_order_item() {
    let db = Db::open_in_memory().unwrap();
    db.with(|c| {
        c.execute_batch(
            "INSERT INTO expansion(code, name) VALUES ('a','A');
             INSERT INTO printing(id, expansion_code, name, number, rarity, image_url, image_large_url, search_text)
               VALUES ('mtg:a:1','a','Card','1','common','u','l','card');
             INSERT INTO collection_item(id, printing_id, created_at, updated_at) VALUES (1,'mtg:a:1','x','x');
             INSERT INTO listing(id, item_id, market, updated_at) VALUES (1, 1, 'ct', 'x');",
        )?;
        add_order(c, "ct", "1")?;
        c.execute("INSERT INTO order_item(order_id, listing_id, name, market_item_id) VALUES (1, 1, 'Card', 'a')", [])?;
        // the same market line cannot be stored twice for an order; blank ids can
        assert!(c
            .execute("INSERT INTO order_item(order_id, name, market_item_id) VALUES (1, 'Card', 'a')", [])
            .is_err());
        c.execute("INSERT INTO order_item(order_id, name) VALUES (1, 'B')", [])?;
        c.execute("INSERT INTO order_item(order_id, name) VALUES (1, 'C')", [])?;
        c.execute("DELETE FROM listing", [])?;
        let l: Option<i64> =
            c.query_row("SELECT listing_id FROM order_item WHERE market_item_id = 'a'", [], |r| r.get(0))?;
        assert_eq!(l, None);
        let n: i64 = c.query_row("SELECT COUNT(*) FROM order_item", [], |r| r.get(0))?;
        assert_eq!(n, 3);
        Ok(())
    })
    .unwrap();
}
