//! Purchase lots: their sequence of codes, the figures computed from their items, the tabs and KPIs of the Purchases
//! page, their attachments and listing their unlisted copies (`ledger/purchases.py`, `api/purchases.py`).
//!
//! Every count of a lot is in copies (the sum of the items' quantities):
//!
//! - cards: the copies of its items; while it has none, `cards_estimate`.
//! - progress: sorted = copies of its items (sorted into the collection); graded = the same copies; priced = copies
//!   of items with an active listing or a cost; listed = copies of items with a published listing; total = the
//!   larger of sorted and `cards_estimate`.
//! - unlisted: copies of items in stock without an active listing (any market).

use std::collections::HashMap;

use chrono::{Duration, NaiveDate};
use rusqlite::types::Value as Sql;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};

use crate::collection::items::{
    fail, field, integer, keep, stringify, text, FieldErrors, REQUIRED,
};
use crate::collection::query::{
    add_range, day, enum_values, like_contains, marks, param, range, Where,
};
use crate::collection::timestamp;
use crate::domain::Market;
use crate::money;
use crate::orders::shipments::today;
use crate::sale::listings;
use crate::search::{page_of, PAGE_SIZE};
use crate::Result;

/// Days the KPIs look back.
pub const KPI_DAYS: i64 = 30;

pub const TYPES: [(&str, &str); 4] = [
    ("collection", "Collection"),
    ("buylist", "Buylist"),
    ("restock", "Restock"),
    ("trade_in", "Trade-in"),
];
pub const PAID_BY: [(&str, &str); 6] = [
    ("cash", "Cash"),
    ("bank_transfer", "Bank transfer"),
    ("paypal", "PayPal"),
    ("card", "Card"),
    ("store_credit", "Store credit"),
    ("other", "Other"),
];
pub const STATUSES: [(&str, &str); 5] = [
    ("in_post", "In the post"),
    ("received", "Received"),
    ("grading", "Grading"),
    ("listing", "Listing"),
    ("done", "Done"),
];
/// Still to sort or grade.
const TO_PROCESS: &str = "('in_post','received','grading')";

/// The tabs of the Purchases page: key, label, filter on the lots.
const TABS: [(&str, &str, Option<&str>); 4] = [
    ("all", "All", None),
    (
        "to_grade",
        "To grade",
        Some("t.status IN ('in_post','received','grading')"),
    ),
    ("listing", "Listing", Some("t.status = 'listing'")),
    ("done", "Done", Some("t.status = 'done'")),
];

fn label(table: &[(&str, &'static str)], code: &str) -> String {
    table
        .iter()
        .find(|(c, _)| *c == code)
        .map_or(code, |(_, l)| l)
        .to_owned()
}

pub fn code_of(number: i64) -> String {
    format!("PL-{number:04}")
}

fn next_number(conn: &Connection) -> Result<i64> {
    let last: Option<i64> =
        conn.query_row("SELECT MAX(number) FROM purchase_lot", [], |r| r.get(0))?;
    Ok(last.unwrap_or(0) + 1)
}

pub fn next_code(conn: &Connection) -> Result<String> {
    Ok(code_of(next_number(conn)?))
}

// ---- the form ----

/// The fields of a lot as the seller enters them (money in cents).
#[derive(Debug)]
pub struct LotForm {
    kind: String,
    seller: String,
    place: String,
    cards_estimate: Option<i64>,
    price_paid_cents: i64,
    paid_by: String,
    bought_on: String,
    next_step: String,
    status: String,
    notes: String,
}

const FIELDS: [&str; 10] = [
    "type",
    "seller",
    "where",
    "cards_estimate",
    "price_paid",
    "paid_by",
    "bought_on",
    "next_step",
    "status",
    "notes",
];

fn pick(body: &Value, key: &str, choices: &[(&str, &str)]) -> std::result::Result<String, String> {
    let s = field(body, key).map(stringify).unwrap_or_default();
    let s = s.trim();
    if s.is_empty() {
        return Err(REQUIRED.into());
    }
    if choices.iter().any(|(c, _)| *c == s) {
        Ok(s.to_owned())
    } else {
        Err(format!(
            "Select a valid choice. {s} is not one of the available choices."
        ))
    }
}

impl LotForm {
    /// Parses a body in which every field is present or defaulted by the caller (`complete`).
    fn parse(body: &Value) -> std::result::Result<LotForm, FieldErrors> {
        let mut errors = FieldErrors::new();
        let kind = keep(&mut errors, "type", pick(body, "type", &TYPES));
        let seller = keep(&mut errors, "seller", text(body, "seller", 200));
        let place = keep(&mut errors, "where", text(body, "where", 200));
        let cards_estimate = keep(
            &mut errors,
            "cards_estimate",
            integer(body, "cards_estimate", 0),
        );
        let price = match field(body, "price_paid").map(stringify) {
            Some(s) if !s.trim().is_empty() => money::parse(&s),
            _ => Ok(0),
        };
        let price_paid_cents = keep(&mut errors, "price_paid", price);
        let paid_by = keep(&mut errors, "paid_by", pick(body, "paid_by", &PAID_BY));
        let bought_on = keep(
            &mut errors,
            "bought_on",
            match field(body, "bought_on").map(stringify) {
                Some(s) if !s.trim().is_empty() => NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d")
                    .map(|d| d.format("%Y-%m-%d").to_string())
                    .map_err(|_| "Enter a valid date.".to_string()),
                _ => Ok(today().format("%Y-%m-%d").to_string()),
            },
        );
        let next_step = keep(
            &mut errors,
            "next_step",
            text(body, "next_step", usize::MAX),
        );
        let status = keep(&mut errors, "status", pick(body, "status", &STATUSES));
        let notes = keep(&mut errors, "notes", text(body, "notes", usize::MAX));
        match (
            kind,
            seller,
            place,
            cards_estimate,
            price_paid_cents,
            paid_by,
            bought_on,
            next_step,
            status,
            notes,
        ) {
            (
                Some(kind),
                Some(seller),
                Some(place),
                Some(cards_estimate),
                Some(price_paid_cents),
                Some(paid_by),
                Some(bought_on),
                Some(next_step),
                Some(status),
                Some(notes),
            ) if errors.is_empty() => Ok(LotForm {
                kind,
                seller,
                place,
                cards_estimate,
                price_paid_cents,
                paid_by,
                bought_on,
                next_step,
                status,
                notes,
            }),
            _ => Err(errors),
        }
    }

    /// A new lot: the fields left out are blank, except type, paid by and status (their defaults).
    pub fn for_create(body: &Value) -> std::result::Result<LotForm, FieldErrors> {
        let mut full = body.as_object().cloned().unwrap_or_default();
        for (key, default) in [
            ("type", "collection"),
            ("paid_by", "cash"),
            ("status", "in_post"),
        ] {
            full.entry(key).or_insert_with(|| json!(default));
        }
        Self::parse(&Value::Object(full))
    }

    /// A change: a field left out keeps its value.
    pub fn for_update(
        conn: &Connection,
        id: i64,
        body: &Value,
    ) -> Result<Option<std::result::Result<LotForm, FieldErrors>>> {
        let Some(lot) = lot(conn, id)? else {
            return Ok(None);
        };
        let mut full: Map<String, Value> = body.as_object().cloned().unwrap_or_default();
        let current = lot.fields_json();
        for key in FIELDS {
            if !full.contains_key(key) {
                full.insert(key.into(), current[key].clone());
            }
        }
        Ok(Some(Self::parse(&Value::Object(full))))
    }
}

pub fn create(conn: &mut Connection, form: &LotForm) -> Result<(i64, String)> {
    let tx = conn.transaction()?;
    let number = next_number(&tx)?;
    let code = code_of(number);
    tx.execute(
        "INSERT INTO purchase_lot(number, code, type, seller, \"where\", cards_estimate, price_paid_cents, \
         paid_by, bought_on, next_step, status, notes, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            number,
            code,
            form.kind,
            form.seller,
            form.place,
            form.cards_estimate,
            form.price_paid_cents,
            form.paid_by,
            form.bought_on,
            form.next_step,
            form.status,
            form.notes,
            timestamp()
        ],
    )?;
    let id = tx.last_insert_rowid();
    tx.commit()?;
    Ok((id, code))
}

/// Saves the form on lot `id`; returns its code, None when there is no such lot.
pub fn update(conn: &Connection, id: i64, form: &LotForm) -> Result<Option<String>> {
    let changed = conn.execute(
        "UPDATE purchase_lot SET type = ?1, seller = ?2, \"where\" = ?3, cards_estimate = ?4, \
         price_paid_cents = ?5, paid_by = ?6, bought_on = ?7, next_step = ?8, status = ?9, notes = ?10 \
         WHERE id = ?11",
        params![
            form.kind,
            form.seller,
            form.place,
            form.cards_estimate,
            form.price_paid_cents,
            form.paid_by,
            form.bought_on,
            form.next_step,
            form.status,
            form.notes,
            id
        ],
    )?;
    if changed == 0 {
        return Ok(None);
    }
    code_by_id(conn, id)
}

fn code_by_id(conn: &Connection, id: i64) -> Result<Option<String>> {
    Ok(conn
        .query_row("SELECT code FROM purchase_lot WHERE id = ?1", [id], |r| {
            r.get(0)
        })
        .optional()?)
}

/// Deletes the lot (its items stay without a lot, its attachment rows go with it); returns its code and the files
/// of its attachments to delete once this is committed, None when there is no such lot.
pub fn delete(conn: &mut Connection, id: i64) -> Result<Option<(String, Vec<String>)>> {
    let tx = conn.transaction()?;
    let Some(code) = code_by_id(&tx, id)? else {
        return Ok(None);
    };
    let files = {
        let mut stmt = tx.prepare("SELECT file FROM purchase_attachment WHERE lot_id = ?1")?;
        let rows = stmt.query_map([id], |r| r.get::<_, String>(0))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()?
    };
    tx.execute("DELETE FROM purchase_lot WHERE id = ?1", [id])?;
    tx.commit()?;
    Ok(Some((code, files)))
}

// ---- reading ----

/// A lot with the figures of its items.
#[derive(Debug)]
pub struct Lot {
    pub id: i64,
    pub code: String,
    kind: String,
    seller: String,
    place: String,
    cards_estimate: Option<i64>,
    price_paid_cents: i64,
    paid_by: String,
    bought_on: String,
    next_step: String,
    status: String,
    notes: String,
    created_at: String,
    n_items: i64,
    copies: i64,
    priced: i64,
    listed: i64,
    unlisted: i64,
}

impl Lot {
    /// What the form holds, as a body (money as "0.00").
    fn fields_json(&self) -> Value {
        json!({
            "type": self.kind, "seller": self.seller, "where": self.place,
            "cards_estimate": self.cards_estimate,
            "price_paid": money::to_api(Some(self.price_paid_cents)),
            "paid_by": self.paid_by, "bought_on": self.bought_on, "next_step": self.next_step,
            "status": self.status, "notes": self.notes,
        })
    }

    /// Copies of the items, or the estimate while it has none.
    fn cards(&self) -> Option<i64> {
        if self.n_items > 0 {
            Some(self.copies)
        } else {
            self.cards_estimate
        }
    }

    pub fn row(&self) -> Value {
        json!({
            "id": self.id,
            "code": self.code,
            "type": self.kind,
            "type_label": label(&TYPES, &self.kind),
            "seller": self.seller,
            "where": self.place,
            "cards": self.cards(),
            "cards_estimate": self.cards_estimate,
            "price_paid": money::to_api(Some(self.price_paid_cents)),
            "paid_by": self.paid_by,
            "bought_on": self.bought_on,
            "next_step": self.next_step,
            "status": self.status,
            "status_label": label(&STATUSES, &self.status),
            "progress": {
                "sorted": self.copies, "graded": self.copies, "priced": self.priced,
                "listed": self.listed, "total": self.copies.max(self.cards_estimate.unwrap_or(0)),
            },
            "unlisted": self.unlisted,
            "created_at": self.created_at,
        })
    }

    /// The row plus the notes and the attachments.
    pub fn detail(&self, conn: &Connection) -> Result<Value> {
        let mut out = self.row();
        out["notes"] = json!(self.notes);
        out["attachments"] = Value::Array(
            attachments(conn, self.id)?
                .iter()
                .map(Attachment::json)
                .collect(),
        );
        Ok(out)
    }
}

/// Every lot with the figures of its items (one row per lot).
fn base_sql() -> &'static str {
    "SELECT pl.id AS id, pl.number AS number, pl.code AS code, pl.type AS type, pl.seller AS seller, \
       pl.\"where\" AS place, pl.cards_estimate AS cards_estimate, pl.price_paid_cents AS price_paid_cents, \
       pl.paid_by AS paid_by, pl.bought_on AS bought_on, pl.next_step AS next_step, pl.status AS status, \
       pl.notes AS notes, pl.created_at AS created_at, \
       COALESCE(s.n_items, 0) AS n_items, COALESCE(s.copies, 0) AS copies, COALESCE(s.priced, 0) AS priced, \
       COALESCE(s.listed, 0) AS listed, COALESCE(s.unlisted, 0) AS unlisted, \
       CASE WHEN COALESCE(s.n_items, 0) > 0 THEN s.copies ELSE pl.cards_estimate END AS cards \
     FROM purchase_lot pl LEFT JOIN ( \
       SELECT ci.lot_id AS lot_id, COUNT(*) AS n_items, SUM(ci.quantity) AS copies, \
         SUM(CASE WHEN ci.active OR ci.cost_cents IS NOT NULL THEN ci.quantity ELSE 0 END) AS priced, \
         SUM(CASE WHEN ci.published THEN ci.quantity ELSE 0 END) AS listed, \
         SUM(CASE WHEN ci.active THEN 0 ELSE ci.quantity END) AS unlisted \
       FROM (SELECT c.lot_id, c.quantity, c.cost_cents, \
           EXISTS(SELECT 1 FROM listing l WHERE l.item_id = c.id AND l.status != 'sold' \
                  AND l.pending_delete = 0) AS active, \
           EXISTS(SELECT 1 FROM listing l WHERE l.item_id = c.id AND l.status = 'published' \
                  AND l.pending_delete = 0) AS published \
         FROM collection_item c WHERE c.lot_id IS NOT NULL) ci \
       GROUP BY ci.lot_id) s ON s.lot_id = pl.id"
}

fn load(r: &rusqlite::Row) -> rusqlite::Result<Lot> {
    Ok(Lot {
        id: r.get("id")?,
        code: r.get("code")?,
        kind: r.get("type")?,
        seller: r.get("seller")?,
        place: r.get("place")?,
        cards_estimate: r.get("cards_estimate")?,
        price_paid_cents: r.get("price_paid_cents")?,
        paid_by: r.get("paid_by")?,
        bought_on: r.get("bought_on")?,
        next_step: r.get("next_step")?,
        status: r.get("status")?,
        notes: r.get("notes")?,
        created_at: r.get("created_at")?,
        n_items: r.get("n_items")?,
        copies: r.get("copies")?,
        priced: r.get("priced")?,
        listed: r.get("listed")?,
        unlisted: r.get("unlisted")?,
    })
}

pub fn lot(conn: &Connection, id: i64) -> Result<Option<Lot>> {
    Ok(conn
        .query_row(
            &format!("SELECT * FROM ({}) t WHERE t.id = ?1", base_sql()),
            [id],
            load,
        )
        .optional()?)
}

fn filters(params: &HashMap<String, String>) -> Where {
    let mut w = Where::default();
    let like = |name: &str| format!("t.{name} LIKE ? ESCAPE '\\'");
    let code = param(params, "code");
    if !code.is_empty() {
        w.add(like("code"), [Sql::Text(like_contains(code))]);
    }
    let seller = param(params, "seller");
    if !seller.is_empty() {
        w.add(like("seller"), [Sql::Text(like_contains(seller))]);
    }
    if let Some(from) = day(params, "bought_from") {
        w.add(
            "t.bought_on >= ?",
            [Sql::Text(from.format("%Y-%m-%d").to_string())],
        );
    }
    if let Some(to) = day(params, "bought_to") {
        w.add(
            "t.bought_on <= ?",
            [Sql::Text(to.format("%Y-%m-%d").to_string())],
        );
    }
    add_range(&mut w, "t.cards", range(params, "cards", 1));
    add_range(&mut w, "t.price_paid_cents", range(params, "paid", 100));
    let statuses = enum_values(params, "status", |v| STATUSES.iter().any(|(c, _)| *c == v));
    if !statuses.is_empty() {
        w.add(
            format!("t.status IN ({})", marks(statuses.len())),
            statuses.iter().map(|v| Sql::Text(v.clone())),
        );
    }
    w
}

/// SQL order of the validated `ordering` (null values last both ways, then the id); the default is newest bought
/// first.
fn order_sql(params: &HashMap<String, String>) -> String {
    let ordering = param(params, "ordering");
    let (descending, name) = match ordering.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, ordering),
    };
    let expr = match name {
        "code" => "t.code",
        "seller" => "NULLIF(t.seller, '')",
        "bought" => "t.bought_on",
        "cards" => "t.cards",
        "paid" => "t.price_paid_cents",
        _ => return "t.bought_on DESC, t.number DESC, t.id".into(),
    };
    format!(
        "{expr} {} NULLS LAST, t.id",
        if descending { "DESC" } else { "ASC" }
    )
}

fn count(conn: &Connection, sql: &str, args: &[Sql]) -> Result<i64> {
    Ok(conn.query_row(sql, rusqlite::params_from_iter(args.iter()), |r| r.get(0))?)
}

/// The last `KPI_DAYS` days' lots and the lots still waiting to be sorted or graded.
fn kpis(conn: &Connection) -> Result<Value> {
    let since = (today() - Duration::days(KPI_DAYS - 1))
        .format("%Y-%m-%d")
        .to_string();
    let (lots_30d, spent, cards_30d): (i64, i64, i64) = conn.query_row(
        &format!(
            "SELECT COUNT(*), COALESCE(SUM(t.price_paid_cents), 0), COALESCE(SUM(t.cards), 0) \
             FROM ({}) t WHERE t.bought_on >= ?1",
            base_sql()
        ),
        [&since],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let (waiting, waiting_cards): (i64, i64) = conn.query_row(
        &format!(
            "SELECT COUNT(*), COALESCE(SUM(t.cards), 0) FROM ({}) t WHERE t.status IN {TO_PROCESS}",
            base_sql()
        ),
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(json!({
        "spent_30d": money::to_api(Some(spent)),
        "lots_30d": lots_30d,
        "cards_30d": cards_30d,
        "waiting": waiting,
        "waiting_cards": waiting_cards,
    }))
}

/// `GET /api/purchases/`.
pub fn list(conn: &Connection, params: &HashMap<String, String>) -> Result<Value> {
    let mut tab = param(params, "tab");
    if !TABS.iter().any(|(key, _, _)| *key == tab) {
        tab = "all";
    }
    let w = filters(params); // every column filter; the tab is not a column
    let mut tabs = Vec::new();
    let mut shown = None;
    for (key, name, filter) in TABS {
        let sql = format!("SELECT COUNT(*) FROM ({}) t{}", base_sql(), w.sql(filter));
        let n = count(conn, &sql, &w.params)?;
        tabs.push(json!({"key": key, "label": name, "count": n}));
        if key == tab {
            shown = Some((filter, n));
        }
    }
    let (filter, total) = shown.unwrap_or((None, 0));
    let (page, num_pages) = page_of(
        params.get("page").map(String::as_str),
        total as usize,
        PAGE_SIZE,
    );
    let mut stmt = conn.prepare(&format!(
        "SELECT * FROM ({}) t{} ORDER BY {} LIMIT {PAGE_SIZE} OFFSET {}",
        base_sql(),
        w.sql(filter),
        order_sql(params),
        (page - 1) * PAGE_SIZE
    ))?;
    let lots = stmt
        .query_map(rusqlite::params_from_iter(w.params.iter()), load)?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(json!({
        "tab": tab,
        "tabs": tabs,
        "kpis": kpis(conn)?,
        "results": lots.iter().map(Lot::row).collect::<Vec<_>>(),
        "count": total,
        "page": page,
        "num_pages": num_pages,
    }))
}

// ---- attachments ----

#[derive(Debug)]
pub struct Attachment {
    pub id: i64,
    pub file: String,
    pub name: String,
    pub uploaded_at: String,
}

impl Attachment {
    pub fn json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "url": format!("/media/{}", self.file),
            "uploaded_at": self.uploaded_at,
        })
    }
}

fn load_attachment(r: &rusqlite::Row) -> rusqlite::Result<Attachment> {
    Ok(Attachment {
        id: r.get(0)?,
        file: r.get(1)?,
        name: r.get(2)?,
        uploaded_at: r.get(3)?,
    })
}

pub fn attachments(conn: &Connection, lot_id: i64) -> Result<Vec<Attachment>> {
    let mut stmt = conn.prepare(
        "SELECT id, file, name, uploaded_at FROM purchase_attachment WHERE lot_id = ?1 \
         ORDER BY uploaded_at, id",
    )?;
    let rows = stmt.query_map([lot_id], load_attachment)?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

pub fn attachment(conn: &Connection, lot_id: i64, id: i64) -> Result<Option<Attachment>> {
    Ok(conn
        .query_row(
            "SELECT id, file, name, uploaded_at FROM purchase_attachment WHERE lot_id = ?1 AND id = ?2",
            [lot_id, id],
            load_attachment,
        )
        .optional()?)
}

pub fn add_attachment(
    conn: &Connection,
    lot_id: i64,
    file: &str,
    name: &str,
) -> Result<Attachment> {
    let at = timestamp();
    conn.execute(
        "INSERT INTO purchase_attachment(lot_id, file, name, uploaded_at) VALUES (?1, ?2, ?3, ?4)",
        params![lot_id, file, name, at],
    )?;
    Ok(Attachment {
        id: conn.last_insert_rowid(),
        file: file.to_owned(),
        name: name.to_owned(),
        uploaded_at: at,
    })
}

pub fn remove_attachment(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("DELETE FROM purchase_attachment WHERE id = ?1", [id])?;
    Ok(())
}

// ---- listing ----

/// Lists the lot's unlisted items (copies in stock, no active listing on any market) on `markets` as listings to
/// publish, at the price the repricing rules quote or unpriced when none does (priced at the next sync).
/// Returns (items listed, of them listed unpriced).
pub fn list_unlisted(conn: &mut Connection, lot_id: i64, markets: &[Market]) -> Result<(i64, i64)> {
    let tx = conn.transaction()?;
    let ids = {
        let mut stmt = tx.prepare(
            "SELECT c.id FROM collection_item c WHERE c.lot_id = ?1 AND c.quantity > 0 \
             AND NOT EXISTS(SELECT 1 FROM listing l WHERE l.item_id = c.id AND l.status != 'sold' \
                            AND l.pending_delete = 0) ORDER BY c.id",
        )?;
        let rows = stmt.query_map([lot_id], |r| r.get::<_, i64>(0))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()?
    };
    let out = listings::list_items(&tx, &ids, markets)?;
    tx.commit()?;
    Ok(out)
}

/// Failure of the "markets" field of the list form.
pub fn markets_required(errors: &mut FieldErrors) {
    fail(errors, "markets", REQUIRED);
}
