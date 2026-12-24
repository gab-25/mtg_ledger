//! CSV import and export of the collection, as `export_csv` and `import_csv` of CardLedger do them, with the
//! dirty files of real life accepted: BOM, `;` separator (Excel in Italian), `\r\n` line ends.

use std::collections::HashMap;
use std::io::Write;

use rusqlite::{params, Connection, OptionalExtension};

use super::items::MAX_QUANTITY;
use super::timestamp;
use crate::domain::{Condition, Language};
use crate::money;
use crate::text::number_key;

/// The columns of the export, in order; the import reads them by name.
pub const FIELDS: [&str; 10] = [
    "name",
    "set",
    "condition",
    "language",
    "foil",
    "quantity",
    "number",
    "variant",
    "cost",
    "location",
];

/// The import found something wrong with the file: the message for its `file` field.
#[derive(Debug)]
pub enum CsvError {
    Invalid(String),
    Db(crate::Error),
}

impl From<rusqlite::Error> for CsvError {
    fn from(e: rusqlite::Error) -> Self {
        CsvError::Db(e.into())
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ImportResult {
    /// Rows that started a new stack.
    pub imported: i64,
    /// Rows that replaced a stack the collection (or an earlier row) already had.
    pub merged: i64,
    /// "Line 3: MH2 #999" / "Line 4: DMU Mystery Box"
    pub unmatched: Vec<String>,
}

fn invalid(message: impl Into<String>) -> CsvError {
    CsvError::Invalid(message.into())
}

/// Writes the whole collection, oldest stack first, with the header row and `\r\n` line ends.
pub fn export(conn: &Connection, out: &mut impl Write) -> crate::Result<()> {
    let mut w = ::csv::WriterBuilder::new()
        .terminator(::csv::Terminator::CRLF)
        .from_writer(out);
    let io = |e: ::csv::Error| crate::Error::Source(format!("cannot write the CSV: {e}"));
    w.write_record(FIELDS).map_err(io)?;
    let mut stmt = conn.prepare(
        "SELECT p.name, p.expansion_code, ci.condition, ci.language, ci.foil, ci.quantity, p.number, p.variant, \
         ci.cost_cents, ci.location FROM collection_item ci JOIN printing p ON p.id = ci.printing_id \
         ORDER BY ci.id",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        w.write_record([
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            if r.get::<_, bool>(4)? { "1" } else { "0" }.to_owned(),
            r.get::<_, i64>(5)?.to_string(),
            r.get::<_, String>(6)?,
            r.get::<_, String>(7)?,
            money::to_api(r.get::<_, Option<i64>>(8)?).unwrap_or_default(),
            r.get::<_, String>(9)?,
        ])
        .map_err(io)?;
    }
    w.flush()
        .map_err(|e| crate::Error::Source(format!("cannot write the CSV: {e}")))?;
    Ok(())
}

/// `;` when the header line has more of them than commas (outside quotes), else `,`.
fn delimiter(text: &str) -> u8 {
    let (mut commas, mut semicolons, mut quoted) = (0, 0, false);
    for c in text.chars() {
        match c {
            '"' => quoted = !quoted,
            '\n' | '\r' if !quoted => break,
            ',' if !quoted => commas += 1,
            ';' if !quoted => semicolons += 1,
            _ => {}
        }
    }
    if semicolons > commas {
        b';'
    } else {
        b','
    }
}

fn choice<T>(
    value: &str,
    default: T,
    from_code: fn(&str) -> Option<T>,
    name: &str,
    line: usize,
) -> Result<T, CsvError> {
    let value = value.trim().to_uppercase();
    if value.is_empty() {
        return Ok(default);
    }
    from_code(&value).ok_or_else(|| invalid(format!("Line {line}: invalid {name} '{value}'")))
}

/// The cost column in cents: None when blank, else a non-negative amount (a comma is a decimal point).
fn csv_cost(value: &str, line: usize) -> Result<Option<i64>, CsvError> {
    if value.is_empty() {
        return Ok(None);
    }
    let value = value.replace(',', ".");
    // more than 2 decimals are quantized half-even, as Python's Decimal.quantize does (the item form rejects them)
    let mut rounded = value.trim().to_string();
    if let Some((_, frac)) = value.trim().split_once('.') {
        if frac.len() > 2 && frac.bytes().all(|b| b.is_ascii_digit()) {
            if let Ok(d) = value.trim().parse::<rust_decimal::Decimal>() {
                rounded = d
                    .round_dp_with_strategy(2, rust_decimal::RoundingStrategy::MidpointNearestEven)
                    .to_string();
            }
        }
    }
    money::parse(&rounded)
        .map(Some)
        .map_err(|_| invalid(format!("Line {line}: invalid cost '{value}'")))
}

/// The catalog printing (id, kind) of this set and collector number (leading zeros and case ignored). With a
/// variant: that one; without: the plain printing when there is one, else the only match. Without a number: the
/// only printing of the set with no number and this name (sealed products).
fn find_printing(
    conn: &Connection,
    set: &str,
    number: &str,
    variant: &str,
    name: &str,
) -> rusqlite::Result<Option<(String, String)>> {
    let set = set.trim().to_lowercase();
    let pair = |r: &rusqlite::Row| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?));
    if number.trim().is_empty() {
        if name.trim().is_empty() {
            return Ok(None);
        }
        let mut stmt = conn.prepare_cached(
            "SELECT id, kind FROM printing WHERE expansion_code = ?1 AND number = '' \
             AND name = ?2 COLLATE NOCASE LIMIT 2",
        )?;
        let matches = stmt
            .query_map(params![set, name.trim()], pair)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        return Ok(if matches.len() == 1 {
            matches.into_iter().next()
        } else {
            None
        });
    }
    let key = number_key(number);
    if key.is_empty() {
        return Ok(None);
    }
    let mut stmt = conn.prepare_cached(
        "SELECT id, kind, variant FROM printing WHERE expansion_code = ?1 AND number_key = ?2 ORDER BY variant",
    )?;
    let matches = stmt
        .query_map(params![set, key], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let found = if !variant.is_empty() {
        matches.iter().find(|m| m.2 == variant)
    } else if let Some(plain) = matches.iter().find(|m| m.2.is_empty()) {
        Some(plain)
    } else if matches.len() == 1 {
        matches.first()
    } else {
        None
    };
    Ok(found.map(|m| (m.0.clone(), m.1.clone())))
}

/// Writes one row as `import_csv` of CardLedger does: a new stack, or (the oldest) identical stack REPLACED:
/// its quantity is the row's, and its cost and location too when the row has them (blank keeps them), so
/// importing an exported file again changes nothing. Returns whether a stack was created.
#[allow(clippy::too_many_arguments)]
fn put_row(
    tx: &Connection,
    printing_id: &str,
    condition: Condition,
    language: Language,
    foil: bool,
    quantity: i64,
    cost: Option<i64>,
    location: &str,
) -> rusqlite::Result<bool> {
    let stack: Option<i64> = tx
        .query_row(
            "SELECT id FROM collection_item WHERE printing_id = ?1 AND condition = ?2 AND language = ?3 \
             AND foil = ?4 ORDER BY id LIMIT 1",
            params![printing_id, condition.code(), language.code(), foil],
            |r| r.get(0),
        )
        .optional()?;
    let now = timestamp();
    match stack {
        None => {
            tx.execute(
                "INSERT INTO collection_item(printing_id, condition, language, foil, quantity, cost_cents, \
                 location, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
                params![
                    printing_id,
                    condition.code(),
                    language.code(),
                    foil,
                    quantity,
                    cost,
                    location,
                    now
                ],
            )?;
            Ok(true)
        }
        Some(id) => {
            tx.execute(
                "UPDATE collection_item SET quantity = ?2, updated_at = ?3, \
                 location = CASE WHEN ?4 != '' THEN ?4 ELSE location END, \
                 cost_cents = COALESCE(?5, cost_cents) WHERE id = ?1",
                params![id, quantity, now, location, cost],
            )?;
            Ok(false)
        }
    }
}

/// Puts the rows of the CSV in the collection (a row that matches a stack replaces it). All or nothing: a
/// row that cannot be read (quantity, cost, condition, language, location) fails the file and writes nothing;
/// a row with no catalog printing is only reported.
pub fn import(conn: &mut Connection, bytes: &[u8]) -> Result<ImportResult, CsvError> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| invalid("The file is not UTF-8 text."))?
        .trim_start_matches('\u{feff}');
    let mut reader = ::csv::ReaderBuilder::new()
        .delimiter(delimiter(text))
        .flexible(true)
        .from_reader(text.as_bytes());
    let bad = |e: ::csv::Error| invalid(format!("The file is not valid CSV: {e}"));
    let header: Vec<String> = reader
        .headers()
        .map_err(bad)?
        .iter()
        .map(|h| h.trim().to_lowercase())
        .collect();
    if !header.iter().any(|h| h == "set") {
        return Err(invalid("Missing required columns: set"));
    }

    let tx = conn.transaction()?;
    let mut result = ImportResult::default();
    for (n, record) in reader.records().enumerate() {
        let line = n + 2;
        let record = record.map_err(bad)?;
        let row: HashMap<&str, &str> = header
            .iter()
            .enumerate()
            .map(|(i, h)| (h.as_str(), record.get(i).unwrap_or("").trim()))
            .collect();
        let get = |k: &str| row.get(k).copied().unwrap_or("");
        let (set, number, name) = (get("set"), get("number"), get("name"));
        if set.is_empty() || (number.is_empty() && name.is_empty()) {
            continue;
        }
        let quantity = match get("quantity") {
            "" => 1,
            q => q
                .parse::<i64>()
                .map_err(|_| invalid(format!("Line {line}: invalid quantity")))?,
        };
        if quantity < 0 {
            return Err(invalid(format!("Line {line}: quantity must be positive")));
        }
        if quantity > MAX_QUANTITY {
            return Err(invalid(format!("Line {line}: quantity is too large")));
        }
        let cost = csv_cost(get("cost"), line)?;
        let location = get("location");
        if location.chars().count() > 40 {
            return Err(invalid(format!(
                "Line {line}: location longer than 40 characters"
            )));
        }
        let mut condition = choice(
            get("condition"),
            Condition::NearMint,
            Condition::from_code,
            "condition",
            line,
        )?;
        let language = choice(
            get("language"),
            Language::En,
            Language::from_code,
            "language",
            line,
        )?;
        let mut foil = matches!(
            get("foil").to_lowercase().as_str(),
            "1" | "true" | "yes" | "y" | "foil"
        );

        let Some((printing_id, kind)) = find_printing(&tx, set, number, get("variant"), name)?
        else {
            let what = if number.is_empty() {
                name.to_owned()
            } else {
                format!("#{number}")
            };
            result.unmatched.push(format!("Line {line}: {set} {what}"));
            continue;
        };
        if kind == "sealed" {
            (condition, foil) = (Condition::NearMint, false);
        }
        if put_row(
            &tx,
            &printing_id,
            condition,
            language,
            foil,
            quantity,
            cost,
            location,
        )? {
            result.imported += 1;
        } else {
            result.merged += 1;
        }
    }
    tx.commit()?;
    Ok(result)
}
