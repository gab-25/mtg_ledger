//! Writes the catalog (Scryfall rows plus CardTrader links) into SQLite in one transaction. A source that looks
//! truncated never wipes the catalog: the prune step needs the file to hold at least `PRUNE_MIN_SHARE` of the
//! printings currently in the catalog.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::NaiveDate;
use rusqlite::{params, Connection};

use super::matcher::MatchResult;
use super::{CardSet, Row};
use crate::error::{Error, Result};
use crate::text::{number_key, search_text};
use crate::Db;

/// The file must hold at least this share of the printings in the catalog for the missing ones to be pruned.
pub const PRUNE_MIN_SHARE: f64 = 0.5;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportReport {
    pub expansions: usize,
    pub printings: usize,
    /// Printings deleted because the file no longer has them.
    pub pruned: usize,
    /// Printings the file no longer has but something uses: kept with `in_catalog = 0`.
    pub retired: usize,
    pub held_sets: usize,
    /// CardTrader ids written.
    pub ct_added: usize,
    pub conflicts: Vec<String>,
    pub warnings: Vec<String>,
}

pub fn import(
    db: &Db,
    sets: &[CardSet],
    rows: &[Row],
    links: &MatchResult,
    today: NaiveDate,
) -> Result<ImportReport> {
    if rows.is_empty() {
        return Err(Error::Source("catalog import refused: no rows".into()));
    }
    if let Some(r) = rows.iter().find(|r| !r.id.starts_with("mtg:")) {
        return Err(Error::Source(format!(
            "catalog import refused: row id {:?} does not start with \"mtg:\"",
            r.id
        )));
    }
    if let Some(r) = rows.iter().find(|r| r.set_code.is_empty()) {
        return Err(Error::Source(format!(
            "catalog import refused: row {} has no set",
            r.id
        )));
    }
    db.with(|conn| {
        let tx = conn.transaction()?;
        let report = run(&tx, sets, rows, links, today)?;
        tx.commit()?;
        Ok(report)
    })
}

fn run(
    conn: &Connection,
    sets: &[CardSet],
    rows: &[Row],
    links: &MatchResult,
    today: NaiveDate,
) -> Result<ImportReport> {
    let mut report = ImportReport::default();

    // Sets released after today that the db does not know yet are held back, with their rows.
    let known: HashSet<String> = column(conn, "SELECT code FROM expansion")?
        .into_iter()
        .collect();
    let held: HashSet<&str> = sets
        .iter()
        .filter(|s| s.released_at.is_some_and(|d| d > today) && !known.contains(&s.code))
        .map(|s| s.code.as_str())
        .collect();
    report.held_sets = held.len();

    // One row per id, the first wins.
    let mut seen = HashSet::new();
    let rows: Vec<&Row> = rows
        .iter()
        .filter(|r| !held.contains(r.set_code.as_str()) && seen.insert(r.id.as_str()))
        .collect();

    // Sets some row uses; a used set the list lacks is created with its code as name.
    let used: HashSet<&str> = rows.iter().map(|r| r.set_code.as_str()).collect();
    let mut expansions: BTreeMap<&str, (String, Option<String>, bool)> = BTreeMap::new();
    for s in sets.iter().filter(|s| used.contains(s.code.as_str())) {
        expansions.insert(
            &s.code,
            (s.name.clone(), s.released_at.map(|d| d.to_string()), false),
        );
    }
    for code in &used {
        if !expansions.contains_key(code) {
            report.warnings.push(format!(
                "set {code} is not in the set list: named after its code"
            ));
            expansions.insert(code, ((*code).to_owned(), None, true));
        }
    }

    let in_catalog: i64 = conn.query_row(
        "SELECT COUNT(*) FROM printing WHERE in_catalog = 1",
        [],
        |r| r.get(0),
    )?;
    let ids: HashSet<&str> = rows.iter().map(|r| r.id.as_str()).collect();
    let may_prune = ids.len() as f64 >= PRUNE_MIN_SHARE * in_catalog as f64;

    let cardtrader = merge_cardtrader(conn, &rows, links, &mut report)?;

    for (code, (name, released, synthesized)) in &expansions {
        // A set made up for lack of a list entry never overwrites what the db already knows of it.
        let on_conflict = if *synthesized {
            "DO NOTHING"
        } else {
            "DO UPDATE SET name = excluded.name, released_at = excluded.released_at"
        };
        conn.execute(
            &format!(
                "INSERT INTO expansion(code, name, released_at) VALUES (?1, ?2, ?3) \
                 ON CONFLICT(code) {on_conflict}"
            ),
            params![code, name, released],
        )?;
    }
    report.expansions = expansions.len();

    let mut upsert = conn.prepare(
        "INSERT INTO printing(id, expansion_code, kind, name, search_text, number, number_key, variant, rarity, \
             finishes, category, image_url, image_large_url, in_catalog, cm_product_id, ct_blueprint_id, \
             price_eur_cents, price_eur_foil_cents) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, 1, ?14, ?15, ?16, ?17) \
         ON CONFLICT(id) DO UPDATE SET expansion_code = excluded.expansion_code, kind = excluded.kind, \
             name = excluded.name, search_text = excluded.search_text, number = excluded.number, \
             number_key = excluded.number_key, variant = excluded.variant, rarity = excluded.rarity, \
             finishes = excluded.finishes, category = excluded.category, image_url = excluded.image_url, \
             image_large_url = excluded.image_large_url, in_catalog = 1, \
             cm_product_id = COALESCE(excluded.cm_product_id, printing.cm_product_id), \
             ct_blueprint_id = excluded.ct_blueprint_id, price_eur_cents = excluded.price_eur_cents, \
             price_eur_foil_cents = excluded.price_eur_foil_cents",
    )?;
    for r in &rows {
        let finishes = serde_json::to_string(&r.finishes)
            .map_err(|e| Error::Source(format!("finishes of {}: {e}", r.id)))?;
        upsert.execute(params![
            r.id,
            r.set_code,
            r.kind,
            r.name,
            search_text(&r.name),
            r.number,
            number_key(&r.number),
            r.variant,
            r.rarity,
            finishes,
            r.category,
            r.image_url,
            r.image_large_url,
            r.source_cardmarket_id,
            cardtrader.get(r.id.as_str()),
            r.price_eur_cents,
            r.price_eur_foil_cents,
        ])?;
    }
    drop(upsert);
    report.printings = rows.len();

    if may_prune {
        prune(conn, &ids, &mut report)?;
    } else {
        report.warnings.push(format!(
            "prune skipped: the file has {} printings, the catalog {in_catalog}",
            ids.len()
        ));
    }

    conn.execute(
        "UPDATE catalog_state SET imported_at = ?1",
        [chrono::Utc::now().to_rfc3339()],
    )?;
    Ok(report)
}

fn column(conn: &Connection, sql: &str) -> Result<Vec<String>> {
    let mut st = conn.prepare(sql)?;
    let v = st
        .query_map([], |r| r.get(0))?
        .collect::<std::result::Result<Vec<String>, _>>()?;
    Ok(v)
}

/// Printings the file lacks: used ones are retired, the others deleted, then the empty expansions go.
fn prune(conn: &Connection, ids: &HashSet<&str>, report: &mut ImportReport) -> Result<()> {
    let in_use: HashSet<String> = column(
        conn,
        "SELECT DISTINCT printing_id FROM printing_in_use WHERE printing_id IS NOT NULL",
    )?
    .into_iter()
    .collect();
    let mut st = conn.prepare("SELECT id, in_catalog FROM printing")?;
    let all = st
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    drop(st);
    for (id, active) in all {
        if ids.contains(id.as_str()) {
            continue;
        }
        if in_use.contains(&id) {
            if active == 1 {
                conn.execute("UPDATE printing SET in_catalog = 0 WHERE id = ?1", [&id])?;
                report.retired += 1;
            }
        } else {
            conn.execute("DELETE FROM printing WHERE id = ?1", [&id])?;
            report.pruned += 1;
        }
    }
    conn.execute(
        "DELETE FROM expansion WHERE code NOT IN (SELECT expansion_code FROM printing)",
        [],
    )?;
    Ok(())
}

/// The CardTrader id of every row after the merge, from the stored ids and the matcher's links: a stored
/// id is never overwritten, an id is never given to two rows, and twins
/// take the id of their owner.
fn merge_cardtrader<'a>(
    conn: &Connection,
    rows: &[&'a Row],
    links: &MatchResult,
    report: &mut ImportReport,
) -> Result<HashMap<&'a str, i64>> {
    let mut st = conn.prepare("SELECT id, ct_blueprint_id FROM printing")?;
    let stored: HashMap<String, Option<i64>> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<std::result::Result<_, _>>()?;
    drop(st);

    let mut result: HashMap<&str, i64> = HashMap::new();
    for r in rows {
        if let Some(Some(id)) = stored.get(&r.id) {
            result.insert(&r.id, *id);
        }
    }
    let mut candidates: Vec<(&str, i64)> = rows
        .iter()
        .filter(|r| !result.contains_key(r.id.as_str()))
        .filter_map(|r| links.links.get(&r.id).map(|v| (r.id.as_str(), *v)))
        .collect();
    candidates.sort();
    for (rid, id) in &candidates {
        if *id <= 0 {
            return Err(Error::Source(format!(
                "{rid} cardtrader: candidate {id} is not a positive integer"
            )));
        }
    }

    // CardTrader id -> the rows having it in the db or getting it now.
    let mut owners: HashMap<i64, Vec<&str>> = HashMap::new();
    let mut stored_sorted: Vec<(&String, i64)> = stored
        .iter()
        .filter_map(|(k, v)| v.map(|v| (k, v)))
        .collect();
    stored_sorted.sort();
    for (rid, id) in stored_sorted {
        owners.entry(id).or_default().push(rid);
    }
    for (rid, id) in &candidates {
        owners.entry(*id).or_default().push(rid);
    }

    // Stored ids of rows in the file that differ from the candidate are conflicts too.
    let mut stored_rows: Vec<&&Row> = rows
        .iter()
        .filter(|r| result.contains_key(r.id.as_str()))
        .collect();
    stored_rows.sort_by(|a, b| a.id.cmp(&b.id));
    for r in stored_rows {
        if let (Some(found), Some(kept)) = (links.links.get(&r.id), result.get(r.id.as_str())) {
            if found != kept {
                report
                    .conflicts
                    .push(format!("{} cardtrader: stored {kept}, found {found}", r.id));
            }
        }
    }

    let mut added: HashMap<&str, i64> = HashMap::new();
    for (rid, id) in candidates {
        let others: Vec<&str> = owners[&id]
            .iter()
            .copied()
            .filter(|o| *o != rid && links.twins.get(*o).map(String::as_str) != Some(rid))
            .collect();
        if let Some(other) = others.first() {
            report
                .conflicts
                .push(format!("{rid} cardtrader: {id} already on {other}"));
        } else {
            added.insert(rid, id);
        }
    }
    report.ct_added += added.len();
    result.extend(added);

    let in_file: HashSet<&str> = rows.iter().map(|r| r.id.as_str()).collect();
    let mut twins: Vec<(&String, &String)> = links.twins.iter().collect();
    twins.sort();
    for (twin, owner) in twins {
        let Some(twin) = in_file.get(twin.as_str()).copied() else {
            continue;
        };
        let Some(shared) = result.get(owner.as_str()).copied() else {
            continue;
        };
        match result.get(twin).copied() {
            None => {
                result.insert(twin, shared);
                report.ct_added += 1;
            }
            Some(held) if held != shared => report.conflicts.push(format!(
                "{twin} cardtrader: stored {held}, its row {owner} has {shared}"
            )),
            Some(_) => {}
        }
    }
    Ok(result)
}
