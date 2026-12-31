use std::collections::HashMap;

use chrono::NaiveDate;
use ledger::catalog::import::{import, PRUNE_MIN_SHARE};
use ledger::catalog::matcher::MatchResult;
use ledger::catalog::{CardSet, Row};
use ledger::Db;

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, 23).unwrap()
}

fn row(set: &str, number: &str, name: &str) -> Row {
    Row {
        id: format!("mtg:{set}:{number}"),
        kind: "card".into(),
        name: name.into(),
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

fn set(code: &str, released: Option<(i32, u32, u32)>) -> CardSet {
    CardSet {
        code: code.into(),
        name: format!("Set {code}"),
        released_at: released.map(|(y, m, d)| NaiveDate::from_ymd_opt(y, m, d).unwrap()),
    }
}

fn links(pairs: &[(&str, i64)]) -> MatchResult {
    MatchResult {
        links: pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
        ..Default::default()
    }
}

fn count(db: &Db, sql: &str) -> i64 {
    db.with(|c| Ok(c.query_row(sql, [], |r| r.get(0))?))
        .unwrap()
}

fn ct(db: &Db, id: &str) -> Option<i64> {
    db.with(|c| {
        Ok(c.query_row(
            "SELECT ct_blueprint_id FROM printing WHERE id = ?1",
            [id],
            |r| r.get(0),
        )?)
    })
    .unwrap()
}

fn dump(db: &Db) -> Vec<String> {
    db.with(|c| {
        let mut st = c.prepare(
            "SELECT id || '|' || expansion_code || '|' || in_catalog || '|' || IFNULL(ct_blueprint_id, '') \
             FROM printing ORDER BY id",
        )?;
        let v = st.query_map([], |r| r.get(0))?.collect::<std::result::Result<Vec<String>, _>>()?;
        Ok(v)
    })
    .unwrap()
}

fn seed(db: &Db, n: usize) {
    let sets = vec![set("a", None)];
    let rows: Vec<Row> = (1..=n).map(|i| row("a", &i.to_string(), "Card")).collect();
    import(db, &sets, &rows, &MatchResult::default(), today()).unwrap();
}

#[test]
fn first_import_writes_sets_and_printings() {
    let db = Db::open_in_memory().unwrap();
    let mut r1 = row("snc", "012a", "Jötun Grunt");
    r1.source_cardmarket_id = Some(77);
    let rows = vec![r1, row("snc", "2", "Urza's Saga")];
    let report = import(
        &db,
        &[set("snc", Some((2022, 4, 29))), set("unused", None)],
        &rows,
        &links(&[("mtg:snc:012a", 5)]),
        today(),
    )
    .unwrap();
    assert_eq!(report.expansions, 1);
    assert_eq!(report.printings, 2);
    assert_eq!(report.ct_added, 1);
    assert!(report.conflicts.is_empty());
    assert_eq!(count(&db, "SELECT COUNT(*) FROM expansion"), 1);
    let (st, nk, cm, inc): (String, String, Option<i64>, i64) = db
        .with(|c| {
            Ok(c.query_row(
                "SELECT search_text, number_key, cm_product_id, in_catalog FROM printing WHERE id = 'mtg:snc:012a'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?)
        })
        .unwrap();
    assert_eq!(
        (st.as_str(), nk.as_str(), cm, inc),
        ("jotun grunt", "12A", Some(77), 1)
    );
    assert_eq!(ct(&db, "mtg:snc:012a"), Some(5));
    let imported: Option<String> = db
        .with(|c| Ok(c.query_row("SELECT imported_at FROM catalog_state", [], |r| r.get(0))?))
        .unwrap();
    assert!(imported.is_some());
}

#[test]
fn reimport_keeps_existing_cardtrader_id_and_reports_conflict() {
    let db = Db::open_in_memory().unwrap();
    let sets = vec![set("snc", None)];
    let rows = vec![row("snc", "12", "X")];
    import(&db, &sets, &rows, &links(&[("mtg:snc:12", 10)]), today()).unwrap();
    let report = import(&db, &sets, &rows, &links(&[("mtg:snc:12", 11)]), today()).unwrap();
    assert_eq!(ct(&db, "mtg:snc:12"), Some(10));
    assert_eq!(report.ct_added, 0);
    assert_eq!(
        report.conflicts,
        vec!["mtg:snc:12 cardtrader: stored 10, found 11"]
    );
}

#[test]
fn cardmarket_id_is_kept_when_source_has_none() {
    let db = Db::open_in_memory().unwrap();
    let sets = vec![set("a", None)];
    let mut r = row("a", "1", "X");
    r.source_cardmarket_id = Some(9);
    import(&db, &sets, &[r], &MatchResult::default(), today()).unwrap();
    import(
        &db,
        &sets,
        &[row("a", "1", "X")],
        &MatchResult::default(),
        today(),
    )
    .unwrap();
    let cm: Option<i64> = db
        .with(|c| Ok(c.query_row("SELECT cm_product_id FROM printing", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(cm, Some(9));
}

#[test]
fn cardtrader_id_is_never_given_to_two_rows() {
    let db = Db::open_in_memory().unwrap();
    let sets = vec![set("a", None)];
    let rows = vec![row("a", "1", "X"), row("a", "2", "X"), row("a", "3", "X")];
    // Same run finds 7 for two rows: both get none.
    let report = import(
        &db,
        &sets,
        &rows,
        &links(&[("mtg:a:1", 7), ("mtg:a:2", 7), ("mtg:a:3", 8)]),
        today(),
    )
    .unwrap();
    assert_eq!(ct(&db, "mtg:a:1"), None);
    assert_eq!(ct(&db, "mtg:a:2"), None);
    assert_eq!(ct(&db, "mtg:a:3"), Some(8));
    assert_eq!(report.ct_added, 1);
    assert_eq!(report.conflicts.len(), 2);
    // Id 8 is already in the db on row 3: a candidate for row 1 is a conflict.
    let report = import(&db, &sets, &rows, &links(&[("mtg:a:1", 8)]), today()).unwrap();
    assert_eq!(ct(&db, "mtg:a:1"), None);
    assert_eq!(
        report.conflicts,
        vec!["mtg:a:1 cardtrader: 8 already on mtg:a:3"]
    );
}

#[test]
fn twins_take_the_id_of_their_owner() {
    let db = Db::open_in_memory().unwrap();
    let sets = vec![set("a", None)];
    let rows = vec![row("a", "1", "X"), row("a", "1★", "X")];
    let mut m = links(&[("mtg:a:1", 5)]);
    m.twins = HashMap::from([("mtg:a:1★".to_string(), "mtg:a:1".to_string())]);
    let report = import(&db, &sets, &rows, &m, today()).unwrap();
    assert_eq!(ct(&db, "mtg:a:1"), Some(5));
    assert_eq!(ct(&db, "mtg:a:1★"), Some(5));
    assert_eq!(report.ct_added, 2);
    assert!(report.conflicts.is_empty());
    // Re-importing is stable.
    let report = import(&db, &sets, &rows, &m, today()).unwrap();
    assert_eq!(report.ct_added, 0);
    assert!(report.conflicts.is_empty());
}

#[test]
fn missing_printings_are_deleted_or_retired_when_in_use() {
    let db = Db::open_in_memory().unwrap();
    let sets = vec![set("a", None), set("b", None)];
    let rows = vec![
        row("a", "1", "X"),
        row("a", "2", "X"),
        row("b", "1", "X"),
        row("a", "3", "X"),
        row("a", "4", "X"),
    ];
    import(&db, &sets, &rows, &MatchResult::default(), today()).unwrap();
    db.with(|c| {
        c.execute_batch(
            "DROP VIEW printing_in_use; CREATE VIEW printing_in_use(printing_id) AS SELECT 'mtg:a:2'",
        )?;
        Ok(())
    })
    .unwrap();
    let report = import(
        &db,
        &sets,
        &[rows[0].clone(), rows[3].clone(), rows[4].clone()],
        &MatchResult::default(),
        today(),
    )
    .unwrap();
    assert_eq!(report.retired, 1);
    assert_eq!(report.pruned, 1);
    assert_eq!(
        count(&db, "SELECT in_catalog FROM printing WHERE id = 'mtg:a:2'"),
        0
    );
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM printing WHERE id = 'mtg:b:1'"),
        0
    );
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM expansion WHERE code = 'b'"),
        0
    );
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM expansion WHERE code = 'a'"),
        1
    );
}

#[test]
fn truncated_file_does_not_prune() {
    assert_eq!(PRUNE_MIN_SHARE, 0.5);
    let db = Db::open_in_memory().unwrap();
    seed(&db, 100);
    let rows: Vec<Row> = (1..=40).map(|i| row("a", &i.to_string(), "Card")).collect();
    let report = import(
        &db,
        &[set("a", None)],
        &rows,
        &MatchResult::default(),
        today(),
    )
    .unwrap();
    assert_eq!(report.pruned, 0);
    assert_eq!(report.retired, 0);
    assert_eq!(count(&db, "SELECT COUNT(*) FROM printing"), 100);
    assert!(!report.warnings.is_empty());
}

#[test]
fn empty_file_is_refused_and_db_unchanged() {
    let db = Db::open_in_memory().unwrap();
    seed(&db, 3);
    let before = dump(&db);
    assert!(import(
        &db,
        &[set("a", None)],
        &[],
        &MatchResult::default(),
        today()
    )
    .is_err());
    assert_eq!(dump(&db), before);
}

#[test]
fn invalid_ids_are_refused() {
    let db = Db::open_in_memory().unwrap();
    let mut bad = row("a", "1", "X");
    bad.id = "ygo:a:1".into();
    assert!(import(
        &db,
        &[set("a", None)],
        &[bad],
        &MatchResult::default(),
        today()
    )
    .is_err());
    assert_eq!(count(&db, "SELECT COUNT(*) FROM printing"), 0);
}

#[test]
fn future_set_not_yet_known_is_held_back() {
    let db = Db::open_in_memory().unwrap();
    // "old" is already in the db, "new" is released tomorrow and unknown.
    seed_set(&db, "old");
    let sets = vec![
        set("old", Some((2027, 1, 1))),
        set("new", Some((2026, 12, 24))),
        set("a", None),
    ];
    let rows = vec![
        row("old", "1", "X"),
        row("new", "1", "X"),
        row("a", "1", "X"),
    ];
    let report = import(&db, &sets, &rows, &MatchResult::default(), today()).unwrap();
    assert_eq!(report.held_sets, 1);
    assert_eq!(report.printings, 2);
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM expansion WHERE code = 'new'"),
        0
    );
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM printing WHERE id = 'mtg:new:1'"),
        0
    );
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM printing WHERE id = 'mtg:old:1'"),
        1
    );
}

fn seed_set(db: &Db, code: &str) {
    import(
        db,
        &[set(code, None)],
        &[row(code, "9", "Seed")],
        &MatchResult::default(),
        today(),
    )
    .unwrap();
}

#[test]
fn set_missing_from_the_list_is_created_with_a_warning() {
    let db = Db::open_in_memory().unwrap();
    let report = import(
        &db,
        &[],
        &[row("zz", "1", "X")],
        &MatchResult::default(),
        today(),
    )
    .unwrap();
    assert_eq!(report.expansions, 1);
    assert_eq!(report.warnings.len(), 1);
    let name: String = db
        .with(|c| {
            Ok(
                c.query_row("SELECT name FROM expansion WHERE code = 'zz'", [], |r| {
                    r.get(0)
                })?,
            )
        })
        .unwrap();
    assert_eq!(name, "zz");
}

#[test]
fn failure_mid_import_rolls_back() {
    let db = Db::open_in_memory().unwrap();
    seed(&db, 3);
    let before = dump(&db);
    let mut bad = row("a", "50", "X");
    bad.kind = "bogus".into(); // violates the CHECK on printing.kind
    let rows = vec![row("a", "1", "Changed"), bad, row("a", "51", "X")];
    let err = import(
        &db,
        &[set("a", None)],
        &rows,
        &links(&[("mtg:a:1", 3)]),
        today(),
    );
    assert!(err.is_err());
    assert_eq!(dump(&db), before);
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM printing WHERE name = 'Changed'"),
        0
    );
}

#[test]
fn set_missing_from_list_keeps_existing_name_and_date() {
    let db = Db::open_in_memory().unwrap();
    import(
        &db,
        &[set("a", Some((2020, 1, 1)))],
        &[row("a", "1", "X")],
        &MatchResult::default(),
        today(),
    )
    .unwrap();
    let report = import(
        &db,
        &[],
        &[row("a", "1", "X")],
        &MatchResult::default(),
        today(),
    )
    .unwrap();
    assert_eq!(report.warnings.len(), 1);
    let (name, released): (String, Option<String>) = db
        .with(|c| {
            Ok(c.query_row(
                "SELECT name, released_at FROM expansion WHERE code = 'a'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .unwrap();
    assert_eq!(
        (name.as_str(), released.as_deref()),
        ("Set a", Some("2020-01-01"))
    );
}

#[test]
fn a_printing_used_only_by_a_scan_line_is_retired_not_deleted() {
    let db = Db::open_in_memory().unwrap();
    let sets = vec![set("a", None)];
    let rows = vec![
        row("a", "1", "X"),
        row("a", "2", "X"),
        row("a", "3", "X"),
        row("a", "4", "X"),
        row("a", "5", "X"),
    ];
    import(&db, &sets, &rows, &MatchResult::default(), today()).unwrap();
    db.with(|c| {
        c.execute(
            "INSERT INTO scan_session(uuid, created_at, updated_at) VALUES ('s', 't', 't')",
            [],
        )?;
        c.execute(
            "INSERT INTO scan_line(uuid, session_id, printing_id, condition, created_at, updated_at) \
             VALUES ('l', 1, 'mtg:a:2', 'NM', 't', 't')",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    let report = import(
        &db,
        &sets,
        &[rows[0].clone(), rows[3].clone(), rows[4].clone()],
        &MatchResult::default(),
        today(),
    )
    .unwrap();
    assert_eq!((report.retired, report.pruned), (1, 1));
    assert_eq!(
        count(&db, "SELECT in_catalog FROM printing WHERE id = 'mtg:a:2'"),
        0
    );
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM printing WHERE id = 'mtg:a:3'"),
        0
    );
}

#[test]
fn prices_are_stored_and_overwritten() {
    let db = Db::open_in_memory().unwrap();
    let sets = vec![set("lea", None)];
    let mut first = row("lea", "161", "Black Lotus");
    first.price_eur_cents = Some(500);
    first.price_eur_foil_cents = Some(900);
    import(&db, &sets, &[first], &MatchResult::default(), today()).unwrap();
    let mut second = row("lea", "161", "Black Lotus");
    second.price_eur_foil_cents = Some(950);
    import(&db, &sets, &[second], &MatchResult::default(), today()).unwrap();
    let prices: (Option<i64>, Option<i64>) = db
        .with(|c| {
            Ok(c.query_row(
                "SELECT price_eur_cents, price_eur_foil_cents FROM printing WHERE id = 'mtg:lea:161'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .unwrap();
    assert_eq!(prices, (None, Some(950)));
}
