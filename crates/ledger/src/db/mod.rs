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
}
