#![allow(dead_code)]
//! A small Magic catalog for the search tests: the CardLedger test catalog plus the cases of the review focus.

pub mod http;
pub mod sync_plan;

use ledger::text::{number_key, search_text};
use ledger::Db;
use rusqlite::{params, Connection};

pub fn expansion(conn: &Connection, code: &str, name: &str, released: Option<&str>) {
    conn.execute(
        "INSERT OR IGNORE INTO expansion(code, name, released_at) VALUES (?1, ?2, ?3)",
        params![code, name, released],
    )
    .unwrap();
}

/// Adds a printing (its expansion must exist); the id follows the catalog's `mtg:<set>:<number>[:<variant>]`.
pub fn printing(
    conn: &Connection,
    set: &str,
    number: &str,
    name: &str,
    kind: &str,
    category: &str,
) -> String {
    printing_with(conn, set, number, "", name, kind, category, "")
}

#[allow(clippy::too_many_arguments)]
pub fn printing_with(
    conn: &Connection,
    set: &str,
    number: &str,
    variant: &str,
    name: &str,
    kind: &str,
    category: &str,
    rarity: &str,
) -> String {
    let mut id = format!("mtg:{set}:{number}");
    if !variant.is_empty() {
        id.push(':');
        id.push_str(variant);
    }
    conn.execute(
        "INSERT INTO printing(id, expansion_code, kind, name, search_text, number, number_key, variant, rarity, \
         finishes, category, image_url, image_large_url) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, '[\"nonfoil\",\"foil\"]', ?10, ?11, ?11)",
        params![
            id,
            set,
            kind,
            name,
            search_text(name),
            number,
            number_key(number),
            variant,
            rarity,
            category,
            if kind == "card" { "https://cards.scryfall.io/x.jpg" } else { "" },
        ],
    )
    .unwrap();
    id
}

/// The CardLedger test catalog: six expansions, 14 printings.
pub fn seed(db: &Db) {
    db.with(|c| {
        for (code, name, date) in [
            ("mh2", "Modern Horizons 2", "2021-06-18"),
            ("neo", "Kamigawa: Neon Dynasty", "2022-02-18"),
            ("dmr", "Dominaria Remastered", "2023-01-13"),
            ("dmu", "Dominaria United", "2022-09-09"),
            (
                "ltr",
                "The Lord of the Rings: Tales of Middle-earth",
                "2023-06-23",
            ),
            ("2xm", "Double Masters", "2020-08-07"),
        ] {
            expansion(c, code, name, Some(date));
        }
        for (set, number, name, kind, category) in [
            ("mh2", "138", "Ragavan, Nimble Pilferer", "card", ""),
            ("mh2", "32", "Solitude", "card", ""),
            ("mh2", "259", "Urza’s Saga", "card", ""),
            ("mh2", "157", "Endurance", "card", ""),
            ("neo", "356", "Fable of the Mirror-Breaker", "card", ""),
            ("neo", "141", "Fable of the Mirror-Breaker", "card", ""),
            ("dmr", "45", "Counterspell", "card", ""),
            ("dmu", "107", "Sheoldred, the Apocalypse", "card", ""),
            (
                "dmu",
                "",
                "Dominaria United Draft Booster Box",
                "sealed",
                "booster_box",
            ),
            ("dmu", "", "Dominaria United Playmat", "sealed", "other"),
            ("ltr", "246", "The One Ring", "card", ""),
            ("ltr", "154", "Orcish Bowmasters", "card", ""),
            ("2xm", "179", "Wrenn and Six", "card", ""),
            ("2xm", "107", "Thoughtseize", "card", ""),
        ] {
            let id = printing(c, set, number, name, kind, category);
            if kind == "sealed" {
                // sealed ids are slugs, as the importers write them
                let slug = format!(
                    "mtg:sealed:{}",
                    name.to_lowercase()
                        .replace("dominaria united ", "dmu-")
                        .replace(' ', "-")
                );
                c.execute(
                    "UPDATE printing SET id = ?1 WHERE id = ?2",
                    params![slug, id],
                )
                .unwrap();
            }
        }
        Ok(())
    })
    .unwrap();
}

/// The extra printings of the smart-search tests.
pub fn seed_smart(db: &Db) {
    db.with(|c| {
        for (set, number, name, kind, category) in [
            ("mh2", "10", "Mother of Runes", "card", ""),
            ("dmr", "20", "Queen Mother Ramonda", "card", ""),
            ("dmr", "30", "Lim-Dûl the Necromancer", "card", ""),
            ("dmr", "123", "Urza's Saga", "card", ""),
            ("dmr", "", "Mother of Runes Playmat", "sealed", "other"),
            ("dmr", "40", "Mother of Prunes", "card", ""),
        ] {
            let id = printing(c, set, number, name, kind, category);
            if kind == "sealed" {
                c.execute(
                    "UPDATE printing SET id = 'mtg:sealed:mother-playmat' WHERE id = ?1",
                    [id],
                )
                .unwrap();
            }
        }
        Ok(())
    })
    .unwrap();
}

pub fn names(db: &Db, ids: &[String]) -> Vec<String> {
    db.with(|c| {
        ids.iter()
            .map(|id| {
                Ok(
                    c.query_row("SELECT name FROM printing WHERE id = ?1", [id], |r| {
                        r.get::<_, String>(0)
                    })?,
                )
            })
            .collect()
    })
    .unwrap()
}
