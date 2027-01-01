use chrono::NaiveDate;
use ledger::catalog::import::import;
use ledger::catalog::matcher::MatchResult;
use ledger::catalog::{CardSet, Row};
use ledger::Db;

fn row(set: &str, number: &str) -> Row {
    Row {
        id: format!("mtg:{set}:{number}"),
        kind: "card".into(),
        name: "Card".into(),
        set_code: set.into(),
        number: number.into(),
        variant: String::new(),
        rarity: "common".into(),
        languages: vec!["en".into()],
        finishes: vec!["nonfoil".into()],
        category: String::new(),
        image_url: "u".into(),
        image_large_url: "l".into(),
        source_key: String::new(),
        source_cardmarket_id: None,
        price_eur_cents: None,
        price_eur_foil_cents: None,
    }
}

fn catalog(db: &Db, numbers: &[&str]) {
    let sets = vec![CardSet {
        code: "a".into(),
        name: "Set a".into(),
        released_at: None,
    }];
    let rows: Vec<Row> = numbers.iter().map(|n| row("a", n)).collect();
    let today = NaiveDate::from_ymd_opt(2026, 12, 24).unwrap();
    import(db, &sets, &rows, &MatchResult::default(), today).unwrap();
}

fn count(db: &Db, sql: &str) -> i64 {
    db.with(|c| Ok(c.query_row(sql, [], |r| r.get(0))?))
        .unwrap()
}

fn add_item(db: &Db, printing: &str) -> i64 {
    db.with(|c| {
        c.execute(
            "INSERT INTO collection_item(printing_id, created_at, updated_at) \
             VALUES (?1, '2026-12-24T10:00:00+00:00', '2026-12-24T10:00:00+00:00')",
            [printing],
        )?;
        Ok(c.last_insert_rowid())
    })
    .unwrap()
}

#[test]
fn migration_creates_collection_tables() {
    let db = Db::open_in_memory().unwrap();
    for t in [
        "collection_item",
        "listing",
        "purchase_lot",
        "saved_view",
        "location",
        "settings",
    ] {
        let n = count(
            &db,
            &format!("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = '{t}'"),
        );
        assert_eq!(n, 1, "table {t} missing");
    }
    let cond: String = db
        .with(|c| {
            Ok(c.query_row(
                "SELECT default_condition FROM settings WHERE id = 1",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(cond, "NM");
}

#[test]
fn deleting_an_item_deletes_its_listings() {
    let db = Db::open_in_memory().unwrap();
    catalog(&db, &["1"]);
    let item = add_item(&db, "mtg:a:1");
    db.with(|c| {
        c.execute(
            "INSERT INTO listing(item_id, updated_at) VALUES (?1, '2026-12-24T10:00:00+00:00')",
            [item],
        )?;
        Ok(())
    })
    .unwrap();
    assert_eq!(count(&db, "SELECT COUNT(*) FROM listing"), 1);
    db.with(|c| Ok(c.execute("DELETE FROM collection_item WHERE id = ?1", [item])?))
        .unwrap();
    assert_eq!(count(&db, "SELECT COUNT(*) FROM listing"), 0);
}

#[test]
fn printing_in_collection_is_retired_not_deleted() {
    let db = Db::open_in_memory().unwrap();
    catalog(&db, &["1", "2"]);
    add_item(&db, "mtg:a:1");
    // The new file has 1 of 2 printings: exactly the prune threshold.
    catalog(&db, &["2"]);
    assert_eq!(
        count(&db, "SELECT in_catalog FROM printing WHERE id = 'mtg:a:1'"),
        0
    );
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM printing WHERE id = 'mtg:a:1'"),
        1
    );
    assert_eq!(count(&db, "SELECT COUNT(*) FROM printing_in_use"), 1);
}

#[test]
fn item_rejects_negative_quantity_and_unknown_printing() {
    let db = Db::open_in_memory().unwrap();
    catalog(&db, &["1"]);
    let bad = db.with(|c| {
        Ok(c.execute(
            "INSERT INTO collection_item(printing_id, quantity, created_at, updated_at) VALUES ('mtg:a:1', -1, 'x', 'x')",
            [],
        )?)
    });
    assert!(bad.is_err());
    let bad = db.with(|c| {
        Ok(c.execute(
            "INSERT INTO collection_item(printing_id, created_at, updated_at) VALUES ('nope', 'x', 'x')",
            [],
        )?)
    });
    assert!(bad.is_err());
}
