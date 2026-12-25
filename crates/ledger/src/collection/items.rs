//! Writing the collection one item at a time: add copies of a catalog printing, edit an item, delete it.
//!
//! The forms follow `CatalogItemForm` and `ItemForm` of CardLedger, down to the wording of the field errors.

use std::collections::HashMap;

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;

use super::timestamp;
use crate::domain::{Condition, Language, Market};
use crate::money;
use crate::sale::listings;

/// One list of messages per field: the body of a 400.
pub type FieldErrors = HashMap<String, Vec<String>>;

/// Sealed products are stored as Near Mint and non-foil.
const PRODUCT_CONDITION: Condition = Condition::NearMint;
/// The largest quantity of a stack (a 32-bit integer, as the old database held it).
pub(super) const MAX_QUANTITY: i64 = MAX_QUANTITY_VALUE;
/// The same limit, for the scan API's validation.
pub const MAX_QUANTITY_VALUE: i64 = 2_147_483_647;

#[derive(Debug)]
pub enum ItemError {
    Invalid(FieldErrors),
    NotFound,
    /// The item still has a listing on a market the app would no longer be able to remove.
    OnSale,
    Db(crate::Error),
}

impl From<rusqlite::Error> for ItemError {
    fn from(e: rusqlite::Error) -> Self {
        ItemError::Db(e.into())
    }
}

impl From<crate::Error> for ItemError {
    fn from(e: crate::Error) -> Self {
        ItemError::Db(e)
    }
}

/// The value of a parsed field, or None with its message recorded.
pub(crate) fn keep<T>(errors: &mut FieldErrors, key: &str, r: Result<T, String>) -> Option<T> {
    match r {
        Ok(v) => Some(v),
        Err(m) => {
            fail(errors, key, m);
            None
        }
    }
}

pub(crate) fn fail(errors: &mut FieldErrors, field: &str, message: impl Into<String>) {
    errors.entry(field.into()).or_default().push(message.into());
}

// ---- field parsing, with Django's messages ----

pub(crate) const REQUIRED: &str = "This field is required.";

pub(crate) fn field<'a>(body: &'a Value, key: &str) -> Option<&'a Value> {
    body.get(key).filter(|v| !v.is_null())
}

pub(crate) fn stringify(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        other => other.to_string(),
    }
}

/// A text field: stripped, null/absent is blank.
pub(crate) fn text(body: &Value, key: &str, max: usize) -> Result<String, String> {
    let s = field(body, key).map(stringify).unwrap_or_default();
    let s = s.trim().to_owned();
    let n = s.chars().count();
    if n > max {
        return Err(format!(
            "Ensure this value has at most {max} characters (it has {n})."
        ));
    }
    Ok(s)
}

/// A whole number between `min` and `MAX_QUANTITY`; None when blank.
pub(crate) fn integer(body: &Value, key: &str, min: i64) -> Result<Option<i64>, String> {
    let Some(v) = field(body, key) else {
        return Ok(None);
    };
    let s = stringify(v);
    let s = s.trim();
    if s.is_empty() {
        return Ok(None);
    }
    // Django drops a trailing ".0" before parsing
    let s = match s.split_once('.') {
        Some((int, frac)) if frac.bytes().all(|b| b == b'0') => int,
        _ => s,
    };
    let n: i64 = s.parse().map_err(|_| "Enter a whole number.".to_string())?;
    if n < min {
        return Err(format!(
            "Ensure this value is greater than or equal to {min}."
        ));
    }
    if n > MAX_QUANTITY {
        return Err(format!(
            "Ensure this value is less than or equal to {MAX_QUANTITY}."
        ));
    }
    Ok(Some(n))
}

/// A choice of a closed set; None when blank.
pub(crate) fn choice<T>(
    body: &Value,
    key: &str,
    from_code: fn(&str) -> Option<T>,
) -> Result<Option<T>, String> {
    let Some(v) = field(body, key) else {
        return Ok(None);
    };
    let s = stringify(v);
    if s.is_empty() {
        return Ok(None);
    }
    from_code(&s)
        .map(Some)
        .ok_or_else(|| format!("Select a valid choice. {s} is not one of the available choices."))
}

/// A checkbox: false when absent, "false"/"0" text and zero are false.
pub(crate) fn checkbox(body: &Value, key: &str) -> bool {
    match body.get(key) {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !matches!(s.to_lowercase().as_str(), "" | "false" | "0"),
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        Some(_) => true,
    }
}

/// A cost in cents; None when blank.
fn cost(body: &Value) -> Result<Option<i64>, String> {
    match field(body, "cost").map(stringify) {
        Some(s) if !s.trim().is_empty() => money::parse(&s).map(Some),
        _ => Ok(None),
    }
}

fn lot_code(body: &Value) -> Result<String, String> {
    text(body, "lot", 20)
}

/// The id of the lot of a code (case-insensitive); a blank code is no lot.
fn lot_id(conn: &Connection, code: &str) -> Result<Option<Option<i64>>, ItemError> {
    if code.is_empty() {
        return Ok(Some(None));
    }
    let id = conn
        .query_row(
            "SELECT id FROM purchase_lot WHERE code = ?1 COLLATE NOCASE",
            [code],
            |r| r.get::<_, i64>(0),
        )
        .optional()?;
    Ok(id.map(Some))
}

fn unknown_lot(code: &str) -> String {
    format!("Unknown purchase lot '{code}'.")
}

// ---- add ----

#[derive(Debug)]
pub struct AddForm {
    printing: String,
    condition: Option<Condition>,
    language: Option<Language>,
    foil: bool,
    quantity: i64,
    cost: Option<i64>,
    location: String,
    lot: String,
    list_on: Vec<Market>,
    errors: FieldErrors,
}

impl AddForm {
    /// Reads the body of `POST /api/collection/`; what is wrong with it is kept for `add`, which also checks what
    /// only the database knows (the printing, the lot).
    pub fn from_json(body: &Value) -> AddForm {
        let mut errors = FieldErrors::new();
        let printing =
            keep(&mut errors, "printing", text(body, "printing", 120)).unwrap_or_default();
        let condition = keep(
            &mut errors,
            "condition",
            choice(body, "condition", Condition::from_code),
        )
        .flatten();
        let language = keep(
            &mut errors,
            "language",
            choice(body, "language", Language::from_code),
        )
        .flatten();
        let quantity = keep(&mut errors, "quantity", integer(body, "quantity", 1)).flatten();
        let cost = keep(&mut errors, "cost", cost(body)).flatten();
        let location =
            keep(&mut errors, "location", text(body, "location", 40)).unwrap_or_default();
        let lot = keep(&mut errors, "lot", lot_code(body)).unwrap_or_default();
        let list_on = listings::markets_field(body, "list_on", &mut errors);
        if printing.is_empty() && !errors.contains_key("printing") {
            fail(&mut errors, "printing", REQUIRED);
        }
        if quantity.is_none() && !errors.contains_key("quantity") {
            fail(&mut errors, "quantity", REQUIRED);
        }
        AddForm {
            printing,
            condition,
            language,
            foil: checkbox(body, "foil"),
            quantity: quantity.unwrap_or(1),
            cost,
            location,
            lot,
            list_on,
            errors,
        }
    }
}

/// The copies to put in the collection: a new stack, or added to the identical one.
pub(super) struct Copies<'a> {
    pub printing_id: &'a str,
    pub condition: Condition,
    pub language: Language,
    pub foil: bool,
    pub quantity: i64,
    pub cost: Option<i64>,
    pub location: &'a str,
    pub lot: Option<i64>,
}

/// Adds the copies to the oldest identical stack, or starts one; returns the stack and whether it already existed.
/// What is blank (location, cost, lot) stays as the stack has it. Sealed products must already be normalized.
pub(super) fn put_copies(tx: &Connection, c: &Copies) -> Result<(i64, bool), ItemError> {
    // older rows may hold duplicate stacks: the oldest gets the copies
    let stack: Option<(i64, i64)> = tx
        .query_row(
            "SELECT id, quantity FROM collection_item WHERE printing_id = ?1 AND condition = ?2 AND language = ?3 \
             AND foil = ?4 ORDER BY id LIMIT 1",
            params![c.printing_id, c.condition.code(), c.language.code(), c.foil],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let now = timestamp();
    match stack {
        None => {
            tx.execute(
                "INSERT INTO collection_item(printing_id, condition, language, foil, quantity, cost_cents, location, \
                 lot_id, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)",
                params![
                    c.printing_id,
                    c.condition.code(),
                    c.language.code(),
                    c.foil,
                    c.quantity,
                    c.cost,
                    c.location,
                    c.lot,
                    now
                ],
            )?;
            Ok((tx.last_insert_rowid(), false))
        }
        Some((id, have)) => {
            if have + c.quantity > MAX_QUANTITY {
                let mut errors = FieldErrors::new();
                fail(
                    &mut errors,
                    "quantity",
                    format!(
                        "Ensure this value is less than or equal to {}.",
                        MAX_QUANTITY - have
                    ),
                );
                return Err(ItemError::Invalid(errors));
            }
            // what the form leaves blank stays as the stack has it
            tx.execute(
                "UPDATE collection_item SET quantity = quantity + ?2, updated_at = ?3, \
                 location = CASE WHEN ?4 != '' THEN ?4 ELSE location END, \
                 cost_cents = COALESCE(?5, cost_cents), lot_id = COALESCE(?6, lot_id) WHERE id = ?1",
                params![id, c.quantity, now, c.location, c.cost, c.lot],
            )?;
            Ok((id, true))
        }
    }
}

/// Puts copies saved from a scan into the collection: added to the oldest identical stack, or a new one, with the
/// scan's lot (a blank lot leaves the stack's own). Sealed products are stored as Near Mint and non-foil.
pub fn add_scanned(
    conn: &Connection,
    printing_id: &str,
    condition: Condition,
    language: Language,
    foil: bool,
    quantity: i64,
    lot: Option<i64>,
) -> Result<(), ItemError> {
    let sealed: bool = conn.query_row(
        "SELECT kind = 'sealed' FROM printing WHERE id = ?1",
        [printing_id],
        |r| r.get(0),
    )?;
    let (condition, foil) = if sealed {
        (PRODUCT_CONDITION, false)
    } else {
        (condition, foil)
    };
    put_copies(
        conn,
        &Copies {
            printing_id,
            condition,
            language,
            foil,
            quantity,
            cost: None,
            location: "",
            lot,
        },
    )?;
    Ok(())
}

/// What `add` did: the item, whether the copies were merged into an existing stack, the quantity added and, when
/// listed on markets, the markets listed at a price and the ones listed unpriced.
#[derive(Debug)]
pub struct Added {
    pub id: i64,
    pub merged: bool,
    pub added: i64,
    pub listed: Vec<String>,
    pub waiting: Vec<String>,
}

/// Adds the copies to the oldest identical stack, or starts one, and lists them on the markets asked for.
pub fn add(conn: &mut Connection, form: AddForm) -> Result<Added, ItemError> {
    let mut errors = form.errors;
    let tx = conn.transaction()?;
    let printing: Option<(String, String)> = if form.printing.is_empty() {
        None
    } else {
        tx.query_row(
            "SELECT id, kind FROM printing WHERE id = ?1",
            [&form.printing],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
    };
    if printing.is_none() && !errors.contains_key("printing") {
        fail(&mut errors, "printing", "Unknown catalog printing.");
    }
    let lot = match lot_id(&tx, &form.lot)? {
        Some(id) => id,
        None => {
            fail(&mut errors, "lot", unknown_lot(&form.lot));
            None
        }
    };
    let Some((printing_id, kind)) = printing.filter(|_| errors.is_empty()) else {
        return Err(ItemError::Invalid(errors));
    };

    let default_condition: String = tx.query_row(
        "SELECT default_condition FROM settings WHERE id = 1",
        [],
        |r| r.get(0),
    )?;
    let default = Condition::from_code(&default_condition).unwrap_or(Condition::NearMint);
    let (mut condition, language, mut foil) = (
        form.condition.unwrap_or(default),
        form.language.unwrap_or(Language::En),
        form.foil,
    );
    if kind == "sealed" {
        (condition, foil) = (PRODUCT_CONDITION, false);
    }

    let (id, merged) = put_copies(
        &tx,
        &Copies {
            printing_id: &printing_id,
            condition,
            language,
            foil,
            quantity: form.quantity,
            cost: form.cost,
            location: &form.location,
            lot,
        },
    )?;
    let (listed, waiting) = if form.list_on.is_empty() {
        (Vec::new(), Vec::new())
    } else {
        listings::list_new_copies(&tx, id, &form.list_on, form.quantity)?
    };
    tx.commit()?;
    Ok(Added {
        id,
        merged,
        added: form.quantity,
        listed,
        waiting,
    })
}

// ---- edit ----

#[derive(Debug)]
pub struct ItemForm {
    condition: Condition,
    language: Language,
    foil: bool,
    quantity: i64,
    /// None: not sent, the item keeps its cost; Some(None): cleared.
    cost: Option<Option<i64>>,
    location: Option<String>,
    lot: Option<String>,
    errors: FieldErrors,
}

impl ItemForm {
    /// Reads the body of `PUT /api/collection/{id}/`: condition, language and quantity are required; cost,
    /// location and lot left out keep their value.
    pub fn from_json(body: &Value) -> ItemForm {
        let mut errors = FieldErrors::new();
        let condition = keep(
            &mut errors,
            "condition",
            choice(body, "condition", Condition::from_code),
        )
        .flatten();
        let language = keep(
            &mut errors,
            "language",
            choice(body, "language", Language::from_code),
        )
        .flatten();
        let quantity = keep(&mut errors, "quantity", integer(body, "quantity", 0)).flatten();
        let sent = |key: &str| body.get(key).is_some();
        let cost_v = if sent("cost") {
            keep(&mut errors, "cost", cost(body))
        } else {
            None
        };
        let location = if sent("location") {
            keep(&mut errors, "location", text(body, "location", 40))
        } else {
            None
        };
        let lot = if sent("lot") {
            keep(&mut errors, "lot", lot_code(body))
        } else {
            None
        };
        for (key, missing) in [
            ("condition", condition.is_none()),
            ("language", language.is_none()),
            ("quantity", quantity.is_none()),
        ] {
            if missing && !errors.contains_key(key) {
                fail(&mut errors, key, REQUIRED);
            }
        }
        ItemForm {
            condition: condition.unwrap_or(Condition::NearMint),
            language: language.unwrap_or(Language::En),
            foil: checkbox(body, "foil"),
            quantity: quantity.unwrap_or(0),
            cost: cost_v,
            location,
            lot,
            errors,
        }
    }
}

/// Changes the copies of an item; the printing never changes.
/// Returns the name of its printing.
pub fn update(conn: &mut Connection, id: i64, form: ItemForm) -> Result<String, ItemError> {
    let mut errors = form.errors;
    let tx = conn.transaction()?;
    // (kind, cost, location, lot, name, condition, language, foil) of the printing and the item
    #[allow(clippy::type_complexity)]
    let current: Option<(String, Option<i64>, String, Option<i64>, String, String, String, bool)> = tx
        .query_row(
            "SELECT p.kind, ci.cost_cents, ci.location, ci.lot_id, p.name, ci.condition, ci.language, ci.foil \
             FROM collection_item ci JOIN printing p ON p.id = ci.printing_id WHERE ci.id = ?1",
            [id],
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
                ))
            },
        )
        .optional()?;
    let Some((kind, old_cost, old_location, old_lot, name, old_condition, old_language, old_foil)) =
        current
    else {
        return Err(ItemError::NotFound);
    };
    let lot = match &form.lot {
        None => old_lot,
        Some(code) => match lot_id(&tx, code)? {
            Some(id) => id,
            None => {
                fail(&mut errors, "lot", unknown_lot(code));
                None
            }
        },
    };
    if !errors.is_empty() {
        return Err(ItemError::Invalid(errors));
    }
    // the market prices read for the item's listings describe its condition, language and foil
    let copy_changed = form.condition.code() != old_condition
        || form.language.code() != old_language
        || form.foil != old_foil;
    let (mut condition, mut foil) = (form.condition, form.foil);
    if kind == "sealed" {
        (condition, foil) = (PRODUCT_CONDITION, false);
    }
    tx.execute(
        "UPDATE collection_item SET condition = ?2, language = ?3, foil = ?4, quantity = ?5, cost_cents = ?6, \
         location = ?7, lot_id = ?8, updated_at = ?9 WHERE id = ?1",
        params![
            id,
            condition.code(),
            form.language.code(),
            foil,
            form.quantity,
            form.cost.unwrap_or(old_cost),
            form.location.unwrap_or(old_location),
            lot,
            timestamp()
        ],
    )?;
    if copy_changed {
        listings::clear_market_prices(&tx, id)?;
    }
    tx.commit()?;
    Ok(name)
}

/// SQL condition (on `listing`) of a listing that is, or may be, live on a market and not yet marked for removal:
/// deleting its item would drop it before a sync could take it off the market.
const LIVE_LISTING: &str =
    "status != 'sold' AND pending_delete = 0 AND (market_listing_id != '' OR status = 'published')";

/// Removes an item (its listings go with it); the name of its printing, None when there is no such item.
/// Refused with `OnSale` while a listing may still be live on a market.
pub fn delete(conn: &mut Connection, id: i64) -> std::result::Result<Option<String>, ItemError> {
    let tx = conn.transaction()?;
    let on_sale: bool = tx.query_row(
        &format!("SELECT EXISTS(SELECT 1 FROM listing WHERE item_id = ?1 AND {LIVE_LISTING})"),
        [id],
        |r| r.get(0),
    )?;
    if on_sale {
        return Err(ItemError::OnSale);
    }
    let name: Option<String> = tx
        .query_row(
            "SELECT p.name FROM collection_item ci JOIN printing p ON p.id = ci.printing_id WHERE ci.id = ?1",
            [id],
            |r| r.get(0),
        )
        .optional()?;
    if name.is_some() {
        tx.execute("DELETE FROM collection_item WHERE id = ?1", [id])?;
    }
    tx.commit()?;
    Ok(name)
}

/// What a bulk action does to the selected items.
#[derive(Debug, PartialEq)]
pub enum BulkAction {
    SetLocation(String),
    Delete,
    /// List the items on these markets.
    List(Vec<Market>),
}

/// The body of `POST /api/collection/bulk/`, validated as `BulkForm` of CardLedger is.
#[derive(Debug)]
pub struct BulkForm {
    pub ids: Vec<i64>,
    pub action: BulkAction,
}

impl BulkForm {
    pub fn from_json(body: &Value) -> Result<BulkForm, FieldErrors> {
        let mut errors = FieldErrors::new();
        let ids: Option<Vec<i64>> = body
            .get("ids")
            .and_then(Value::as_array)
            .filter(|a| !a.is_empty())
            .and_then(|a| a.iter().map(Value::as_i64).collect());
        let Some(ids) = ids else {
            fail(&mut errors, "ids", "A non-empty list of item ids.");
            return Err(errors);
        };
        let action = keep(
            &mut errors,
            "action",
            match field(body, "action").map(stringify) {
                None => Err(REQUIRED.to_string()),
                Some(s) if s.is_empty() => Err(REQUIRED.to_string()),
                Some(s) => Ok(s),
            },
        );
        let location =
            keep(&mut errors, "location", text(body, "location", 40)).unwrap_or_default();
        let markets = listings::markets_field(body, "markets", &mut errors);
        let action = match action.as_deref() {
            Some("set_location") => Some(BulkAction::SetLocation(location)),
            Some("delete") => Some(BulkAction::Delete),
            Some("list") => Some(BulkAction::List(if markets.is_empty() {
                vec![Market::CardTrader]
            } else {
                markets
            })),
            Some(other) => {
                fail(
                    &mut errors,
                    "action",
                    format!("Select a valid choice. {other} is not one of the available choices."),
                );
                None
            }
            None => None,
        };
        match action {
            Some(action) if errors.is_empty() => Ok(BulkForm { ids, action }),
            _ => Err(errors),
        }
    }
}

/// The result of a bulk action: the items it found, and for `List` how many were listed (the others had no
/// copies left or were already listed) and how many of those have an unpriced listing.
#[derive(Debug, Default)]
pub struct BulkOutcome {
    pub count: i64,
    /// Items a bulk delete kept because they are still on sale.
    pub on_sale: i64,
    pub listed: i64,
    pub waiting: i64,
}

/// Applies a bulk action to the existing items among `ids` (the others are ignored).
/// Deleting an item deletes its listings too, except that items with a live listing are kept.
pub fn bulk(conn: &mut Connection, form: &BulkForm) -> crate::Result<BulkOutcome> {
    let tx = conn.transaction()?;
    tx.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS bulk_ids(id INTEGER PRIMARY KEY); DELETE FROM bulk_ids;",
    )?;
    {
        let mut ins = tx.prepare("INSERT OR IGNORE INTO bulk_ids(id) VALUES (?1)")?;
        for id in &form.ids {
            ins.execute([id])?;
        }
    }
    let mut outcome = BulkOutcome::default();
    let n = match &form.action {
        BulkAction::List(markets) => {
            let ids: Vec<i64> = tx
                .prepare("SELECT id FROM collection_item WHERE id IN (SELECT id FROM bulk_ids) ORDER BY id")?
                .query_map([], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            (outcome.listed, outcome.waiting) = listings::list_items(&tx, &ids, markets)?;
            ids.len()
        }
        BulkAction::SetLocation(location) => tx.execute(
            "UPDATE collection_item SET location = ?1, updated_at = ?2 WHERE id IN (SELECT id FROM bulk_ids)",
            params![location, timestamp()],
        )?,
        BulkAction::Delete => {
            let live = format!(
                "SELECT item_id FROM listing WHERE {LIVE_LISTING}"
            );
            let found: i64 = tx.query_row(
                "SELECT COUNT(*) FROM collection_item WHERE id IN (SELECT id FROM bulk_ids)",
                [],
                |r| r.get(0),
            )?;
            let deleted = tx.execute(
                &format!("DELETE FROM collection_item WHERE id IN (SELECT id FROM bulk_ids) AND id NOT IN ({live})"),
                [],
            )?;
            outcome.on_sale = found - deleted as i64;
            found as usize
        }
    };
    tx.execute("DELETE FROM bulk_ids", [])?;
    tx.commit()?;
    outcome.count = n as i64;
    Ok(outcome)
}
