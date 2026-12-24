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
fn migration_creates_repricing_tables() {
    let db = Db::open_in_memory().unwrap();
    let t = tables(&db);
    for name in [
        "repricing_rule",
        "repricing_run",
        "repricing_change",
        "purchase_attachment",
    ] {
        assert!(t.contains(&name.to_string()), "missing {name}");
    }
    db.with(|c| {
        c.execute(
            "INSERT INTO repricing_rule(name, created_at, updated_at) VALUES ('r', 't', 't')",
            [],
        )?;
        let row: (i64, String, String, String, i64, i64, String, i64, i64) = c.query_row(
            "SELECT position, kind, markets, reference, adjust_pct_hundredths, adjust_abs_cents, round_to, enabled, draft FROM repricing_rule",
            [],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                ))
            },
        )?;
        assert_eq!(
            row,
            (1, "price".into(), "all".into(), "market".into(), 0, 0, "".into(), 1, 0)
        );
        let conditions: String =
            c.query_row("SELECT conditions FROM repricing_rule", [], |r| r.get(0))?;
        assert_eq!(conditions, "[]");
        for bad in [
            "kind='x'",
            "markets='x'",
            "reference='x'",
            "round_to='0.03'",
        ] {
            let sql = format!("UPDATE repricing_rule SET {bad}");
            assert!(c.execute(&sql, []).is_err(), "{bad} accepted");
        }
        assert!(c
            .execute("INSERT INTO repricing_run(started_at, trigger) VALUES ('t','x')", [])
            .is_err());
        Ok(())
    })
    .unwrap();
}

#[test]
fn deleting_a_rule_keeps_the_change() {
    let db = Db::open_in_memory().unwrap();
    db.with(|c| {
        c.execute(
            "INSERT INTO repricing_rule(name, created_at, updated_at) VALUES ('a','t','t'), ('b','t','t')",
            [],
        )?;
        c.execute("INSERT INTO repricing_run(started_at) VALUES ('t')", [])?;
        c.execute(
            "INSERT INTO repricing_change(run_id, market, new_price_cents, rule_id, floor_rule_id, rule_name) \
             VALUES (1, 'cm', 150, 1, 2, 'a')",
            [],
        )?;
        c.execute("DELETE FROM repricing_rule", [])?;
        let (rule, floor, old, name): (Option<i64>, Option<i64>, Option<i64>, String) = c
            .query_row(
                "SELECT rule_id, floor_rule_id, old_price_cents, rule_name FROM repricing_change",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;
        assert_eq!((rule, floor, old, name.as_str()), (None, None, None, "a"));
        // the run removes its changes
        c.execute("DELETE FROM repricing_run", [])?;
        let n: i64 = c.query_row("SELECT COUNT(*) FROM repricing_change", [], |r| r.get(0))?;
        assert_eq!(n, 0);
        Ok(())
    })
    .unwrap();
}

#[test]
fn deleting_a_lot_deletes_its_attachment_rows() {
    let db = Db::open_in_memory().unwrap();
    db.with(|c| {
        c.execute(
            "INSERT INTO purchase_lot(number, code, bought_on, created_at) VALUES (1, 'PL-0001', '2026-01-01', 't')",
            [],
        )?;
        c.execute(
            "INSERT INTO purchase_attachment(lot_id, file, name, uploaded_at) VALUES (1, 'purchases/x.pdf', 'x.pdf', 't')",
            [],
        )?;
        c.execute("DELETE FROM purchase_lot", [])?;
        let n: i64 = c.query_row("SELECT COUNT(*) FROM purchase_attachment", [], |r| r.get(0))?;
        assert_eq!(n, 0);
        Ok(())
    })
    .unwrap();
}
