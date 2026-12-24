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

#[test]
fn migration_creates_sync_tables() {
    let db = Db::open_in_memory().unwrap();
    let t = tables(&db);
    for name in [
        "market_connection",
        "sync_conflict",
        "sync_log",
        "market_link",
        "expansion_market_link",
    ] {
        assert!(t.contains(&name.to_string()), "missing {name}");
    }
}

#[test]
fn connections_exist_for_both_markets() {
    let db = Db::open_in_memory().unwrap();
    let rows: Vec<(String, String)> = db
        .with(|c| {
            let mut s =
                c.prepare("SELECT market, status FROM market_connection ORDER BY market")?;
            let v = s
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<std::result::Result<Vec<_>, _>>()?;
            Ok(v)
        })
        .unwrap();
    assert_eq!(
        rows,
        vec![
            ("cm".to_string(), "never".to_string()),
            ("ct".to_string(), "never".to_string())
        ]
    );
    let dup = db.with(|c| {
        Ok(c.execute(
            "INSERT INTO market_connection(market, created_at) VALUES ('cm','x')",
            [],
        )?)
    });
    assert!(dup.is_err());
    let bad = db.with(|c| {
        Ok(c.execute(
            "INSERT INTO market_connection(market, created_at) VALUES ('xx','x')",
            [],
        )?)
    });
    assert!(bad.is_err());
}

#[test]
fn deleting_an_item_deletes_its_conflicts() {
    let db = Db::open_in_memory().unwrap();
    db.with(|c| {
        c.execute_batch(
            "INSERT INTO expansion(code, name) VALUES ('a','A');
             INSERT INTO printing(id, expansion_code, name, number, rarity, image_url, image_large_url, search_text)
               VALUES ('mtg:a:1','a','Card','1','common','u','l','card');
             INSERT INTO collection_item(id, printing_id, created_at, updated_at) VALUES (1,'mtg:a:1','x','x');
             INSERT INTO sync_conflict(item_id, local_value, remote_value, created_at) VALUES (1,'1','2','x');
             INSERT INTO market_link(printing_id, ct_blueprint_id) VALUES ('mtg:a:1', 5);
             INSERT INTO expansion_market_link(expansion_code, cm_expansion_name) VALUES ('a','A');",
        )?;
        c.execute("DELETE FROM collection_item WHERE id = 1", [])?;
        let n: i64 = c.query_row("SELECT COUNT(*) FROM sync_conflict", [], |r| r.get(0))?;
        assert_eq!(n, 0);
        Ok(())
    })
    .unwrap();
}
