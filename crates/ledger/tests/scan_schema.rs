use ledger::Db;

fn seed(c: &rusqlite::Connection) {
    c.execute(
        "INSERT INTO expansion(code, name) VALUES ('lea', 'Alpha')",
        [],
    )
    .unwrap();
    c.execute(
        "INSERT INTO printing(id, expansion_code, name, search_text) VALUES ('p1', 'lea', 'Bolt', 'bolt')",
        [],
    )
    .unwrap();
    c.execute(
        "INSERT INTO scan_session(uuid, created_at, updated_at) VALUES ('s1', 't', 't')",
        [],
    )
    .unwrap();
}

fn count(c: &rusqlite::Connection, table: &str) -> i64 {
    c.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

#[test]
fn migration_creates_scan_tables() {
    let db = Db::open_in_memory().unwrap();
    db.with(|c| {
        for name in ["scan_session", "scan_line", "scan_capture"] {
            let n: i64 = c.query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
                [name],
                |r| r.get(0),
            )?;
            assert_eq!(n, 1, "missing {name}");
        }
        seed(c);
        let row: (String, String, String, Option<String>, Option<i64>) = c.query_row(
            "SELECT default_condition, default_language, status, expansion_id, lot_id FROM scan_session",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )?;
        assert_eq!(row, ("NM".into(), "EN".into(), "open".into(), None, None));
        c.execute(
            "INSERT INTO scan_line(uuid, session_id, condition, created_at, updated_at) VALUES ('l1', 1, 'NM', 't', 't')",
            [],
        )?;
        let (printing, language, foil, quantity): (Option<String>, String, i64, i64) = c
            .query_row(
                "SELECT printing_id, language, foil, quantity FROM scan_line",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;
        assert_eq!((printing, language.as_str(), foil, quantity), (None, "", 0, 1));
        let (needs, candidates, read_name, frame): (i64, String, String, Option<Vec<u8>>) = c
            .query_row(
                "SELECT needs_confirmation, candidates, read_name, frame FROM scan_line",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;
        assert_eq!((needs, candidates.as_str(), read_name.as_str(), frame), (0, "[]", "", None));
        for bad in [
            "UPDATE scan_session SET status='x'",
            "UPDATE scan_session SET default_condition='XX'",
            "UPDATE scan_session SET default_language=''",
            "UPDATE scan_line SET condition='XX'",
            "UPDATE scan_line SET language='XX'",
            "UPDATE scan_line SET quantity=-1",
        ] {
            assert!(c.execute(bad, []).is_err(), "{bad} accepted");
        }
        // a duplicate uuid is refused
        assert!(c
            .execute(
                "INSERT INTO scan_session(uuid, created_at, updated_at) VALUES ('s1', 't', 't')",
                []
            )
            .is_err());
        Ok(())
    })
    .unwrap();
}

#[test]
fn capture_is_unique_per_session() {
    let db = Db::open_in_memory().unwrap();
    db.with(|c| {
        seed(c);
        c.execute(
            "INSERT INTO scan_session(uuid, created_at, updated_at) VALUES ('s2', 't', 't')",
            [],
        )?;
        let ins = |session: i64, cap: &str| {
            c.execute(
                "INSERT INTO scan_capture(session_id, capture_id, created_at) VALUES (?1, ?2, 't')",
                rusqlite::params![session, cap],
            )
        };
        ins(1, "a")?;
        assert!(ins(1, "a").is_err());
        ins(1, "b")?;
        ins(2, "a")?;
        Ok(())
    })
    .unwrap();
}

#[test]
fn deleting_a_session_deletes_lines_and_captures() {
    let db = Db::open_in_memory().unwrap();
    db.with(|c| {
        seed(c);
        c.execute(
            "INSERT INTO scan_line(uuid, session_id, condition, created_at, updated_at) VALUES ('l1', 1, 'NM', 't', 't')",
            [],
        )?;
        c.execute(
            "INSERT INTO scan_capture(session_id, capture_id, line_id, created_at) VALUES (1, 'a', 1, 't')",
            [],
        )?;
        // deleting only the line keeps the capture, unlinked
        c.execute(
            "INSERT INTO scan_line(uuid, session_id, condition, created_at, updated_at) VALUES ('l2', 1, 'NM', 't', 't')",
            [],
        )?;
        c.execute(
            "INSERT INTO scan_capture(session_id, capture_id, line_id, created_at) VALUES (1, 'b', 2, 't')",
            [],
        )?;
        c.execute("DELETE FROM scan_line WHERE id = 2", [])?;
        let line: Option<i64> = c.query_row(
            "SELECT line_id FROM scan_capture WHERE capture_id='b'",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(line, None);
        c.execute("DELETE FROM scan_session", [])?;
        assert_eq!(count(c, "scan_line"), 0);
        assert_eq!(count(c, "scan_capture"), 0);
        Ok(())
    })
    .unwrap();
}

#[test]
fn deleting_expansion_or_lot_unlinks_the_session() {
    let db = Db::open_in_memory().unwrap();
    db.with(|c| {
        c.execute("INSERT INTO expansion(code, name) VALUES ('lea', 'Alpha')", [])?;
        c.execute(
            "INSERT INTO purchase_lot(number, code, bought_on, created_at) VALUES (1, 'PL-0001', '2026-01-01', 't')",
            [],
        )?;
        c.execute(
            "INSERT INTO scan_session(uuid, expansion_id, lot_id, created_at, updated_at) VALUES ('s1', 'lea', 1, 't', 't')",
            [],
        )?;
        c.execute("DELETE FROM purchase_lot", [])?;
        let (e, l): (Option<String>, Option<i64>) = c.query_row(
            "SELECT expansion_id, lot_id FROM scan_session",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        assert_eq!((e.as_deref(), l), (Some("lea"), None));
        c.execute("DELETE FROM expansion", [])?;
        let e: Option<String> =
            c.query_row("SELECT expansion_id FROM scan_session", [], |r| r.get(0))?;
        assert_eq!(e, None);
        Ok(())
    })
    .unwrap();
}

#[test]
fn a_printing_in_a_scan_line_cannot_be_deleted() {
    let db = Db::open_in_memory().unwrap();
    db.with(|c| {
        seed(c);
        c.execute(
            "INSERT INTO scan_line(uuid, session_id, printing_id, condition, created_at, updated_at) VALUES ('l1', 1, 'p1', 'NM', 't', 't')",
            [],
        )?;
        assert!(c.execute("DELETE FROM printing WHERE id='p1'", []).is_err());
        assert_eq!(count(c, "printing"), 1);
        c.execute("DELETE FROM scan_line", [])?;
        c.execute("DELETE FROM printing WHERE id='p1'", [])?;
        Ok(())
    })
    .unwrap();
}
