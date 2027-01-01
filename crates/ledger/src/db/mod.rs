use std::path::Path;
use std::sync::{Arc, Mutex};

use rusqlite::Connection;
use rusqlite_migration::{Migrations, M};

use crate::error::{Error, Result};

fn migrations() -> Migrations<'static> {
    Migrations::new(vec![
        M::up(include_str!("migrations/0001_catalog.sql")),
        M::up(include_str!("migrations/0002_collection.sql")),
        M::up(include_str!("migrations/0003_sync.sql")),
        M::up(include_str!("migrations/0004_orders.sql")),
        M::up(include_str!("migrations/0005_repricing_purchases.sql")),
        M::up(include_str!("migrations/0006_scan.sql")),
        M::up(include_str!("migrations/0007_rules_without_game.sql")),
        M::up(include_str!("migrations/0008_printing_prices.sql")),
        M::up(include_str!("migrations/0009_without_cardmarket.sql")),
    ])
}

#[derive(Clone)]
pub struct Db {
    conn: Arc<Mutex<Connection>>,
}

impl Db {
    pub fn open(path: &Path) -> Result<Db> {
        let mut conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Self::init(&mut conn)?;
        Ok(Db {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    pub fn open_in_memory() -> Result<Db> {
        let mut conn = Connection::open_in_memory()?;
        Self::init(&mut conn)?;
        Ok(Db {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    fn init(conn: &mut Connection) -> Result<()> {
        conn.pragma_update(None, "foreign_keys", "ON")?;
        migrations().to_latest(conn)?;
        Ok(())
    }

    pub fn with<T>(&self, f: impl FnOnce(&mut Connection) -> Result<T>) -> Result<T> {
        let mut guard = self.conn.lock().map_err(|_| Error::Poisoned)?;
        f(&mut guard)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_create_catalog_tables() {
        let db = Db::open_in_memory().unwrap();
        db.with(|c| {
            for (kind, name) in [
                ("table", "expansion"),
                ("table", "printing"),
                ("table", "catalog_state"),
                ("view", "printing_in_use"),
            ] {
                let n: i64 = c.query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = ?1 AND name = ?2",
                    [kind, name],
                    |r| r.get(0),
                )?;
                assert_eq!(n, 1, "{kind} {name} missing");
            }
            let id: i64 = c.query_row("SELECT id FROM catalog_state", [], |r| r.get(0))?;
            assert_eq!(id, 1);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn printing_requires_known_expansion() {
        let db = Db::open_in_memory().unwrap();
        let err = db
            .with(|c| {
                c.execute(
                    "INSERT INTO printing(id, expansion_code, name, search_text) \
                     VALUES ('mtg:zzz:1', 'zzz', 'X', 'x')",
                    [],
                )?;
                Ok(())
            })
            .unwrap_err();
        assert!(err.to_string().contains("FOREIGN KEY"), "{err}");
    }

    #[test]
    fn a_catalog_imported_before_prices_has_no_price_date() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrations().to_version(&mut conn, 7).unwrap();
        conn.execute(
            "UPDATE catalog_state SET scryfall_updated_at = '2026-11-26T22:06:24.338+00:00'",
            [],
        )
        .unwrap();
        migrations().to_latest(&mut conn).unwrap();
        let date: Option<String> = conn
            .query_row("SELECT scryfall_updated_at FROM catalog_state", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(date, None);
    }

    #[test]
    fn rules_lose_their_game_conditions() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrations().to_version(&mut conn, 6).unwrap();
        let rarity = r#"{"field":"rarity","op":"in","value":["rare"]}"#;
        for conditions in [
            format!(r#"[{rarity},{{"field":"game","op":"in","value":["pokemon"," MTG "]}}]"#),
            r#"[{"field":"game","op":"in","value":["mtg"]}]"#.to_owned(),
            r#"[{"field":"game","op":"in","value":["pokemon"]}]"#.to_owned(),
            format!("[{rarity}]"),
            "[]".to_owned(),
        ] {
            conn.execute(
                "INSERT INTO repricing_rule(name, conditions, created_at, updated_at) VALUES ('r', ?1, 't', 't')",
                [conditions],
            )
            .unwrap();
        }
        migrations().to_latest(&mut conn).unwrap();
        let mut stmt = conn
            .prepare("SELECT conditions, enabled FROM repricing_rule ORDER BY id")
            .unwrap();
        let after: Vec<(serde_json::Value, bool)> = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?)))
            .unwrap()
            .map(|c| {
                let (conditions, enabled) = c.unwrap();
                (serde_json::from_str(&conditions).unwrap(), enabled)
            })
            .collect();
        let rarity: serde_json::Value = serde_json::from_str(rarity).unwrap();
        assert_eq!(
            after,
            [
                (serde_json::json!([rarity.clone()]), true),
                (serde_json::json!([]), true),
                // the rule that never matched (no "mtg") is gone
                (serde_json::json!([rarity]), true),
                (serde_json::json!([]), true),
            ]
        );
    }
}
