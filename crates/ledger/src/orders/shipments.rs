//! Shipments and the dates around them: the carrier of a shipping method, the shipping deadline and the expected
//! delivery (`shipping.py`), and the shipment recorded once an order is shipped (`services.record_shipment`).

use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc, Weekday};
use chrono_tz::Europe::Rome;
use rusqlite::{params, Connection, OptionalExtension};

use crate::collection::timestamp;
use crate::domain::OrderState;
use crate::Result;

/// Working days to ship when the order does not say.
pub const DEFAULT_SHIPPING_DAYS: i64 = 2;
/// Calendar days to deliver a tracked parcel when the order does not say.
pub const TRACKED_DAYS: i64 = 5;
pub const UNTRACKED_DAYS: i64 = 10;

/// Lower-case words (whole words) of a shipping method and their carrier (first match wins).
const CARRIERS: &[(&str, &str)] = &[
    ("dhl", "DHL"),
    ("ups", "UPS"),
    ("fedex", "FedEx"),
    ("gls", "GLS"),
    ("dpd", "DPD"),
    ("tnt", "TNT"),
    ("brt", "BRT"),
    ("sda", "SDA"),
    ("hermes", "Hermes"),
    ("evri", "Evri"),
    ("postnl", "PostNL"),
    ("royal mail", "Royal Mail"),
    ("colissimo", "La Poste"),
    ("la poste", "La Poste"),
    ("lettre", "La Poste"),
    ("deutsche post", "Deutsche Post"),
    ("warenpost", "Deutsche Post"),
    ("einschreiben", "Deutsche Post"),
    ("correos", "Correos"),
    ("poste italiane", "Poste Italiane"),
    ("raccomandata", "Poste Italiane"),
    ("posta1", "Poste Italiane"),
    ("bpost", "bpost"),
    ("inpost", "InPost"),
];

/// The date (Europe/Rome) of a stored timestamp, None when blank or unreadable.
pub fn local_date(moment: Option<&str>) -> Option<NaiveDate> {
    let moment = moment.filter(|m| !m.is_empty())?;
    let parsed = DateTime::parse_from_rfc3339(moment).ok()?;
    Some(parsed.with_timezone(&Rome).date_naive())
}

/// `day` plus `n` working days (Monday to Friday).
pub fn add_working_days(mut day: NaiveDate, mut n: i64) -> NaiveDate {
    while n > 0 {
        day += Duration::days(1);
        if !matches!(day.weekday(), Weekday::Sat | Weekday::Sun) {
            n -= 1;
        }
    }
    day
}

/// The date an order must be shipped by, None without `paid_at`.
pub fn due_by(paid_at: Option<&str>, max_shipping_days: Option<i64>) -> Option<NaiveDate> {
    let paid = local_date(paid_at)?;
    Some(add_working_days(
        paid,
        max_shipping_days.unwrap_or(DEFAULT_SHIPPING_DAYS),
    ))
}

/// `overdue` (past the deadline), `today`, `ok`; None without a deadline.
pub fn due(deadline: Option<NaiveDate>, today: NaiveDate) -> Option<&'static str> {
    let deadline = deadline?;
    Some(if today > deadline {
        "overdue"
    } else if today == deadline {
        "today"
    } else {
        "ok"
    })
}

/// The date a parcel shipped at `shipped_at` should be delivered by, None without it.
pub fn expected_by(
    shipped_at: Option<&str>,
    max_shipping_days: Option<i64>,
    tracked: bool,
) -> Option<NaiveDate> {
    let shipped = local_date(shipped_at)?;
    let days = max_shipping_days.unwrap_or(if tracked {
        TRACKED_DAYS
    } else {
        UNTRACKED_DAYS
    });
    Some(shipped + Duration::days(days))
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether `word` occurs in `text` bounded by non-word characters (regex `\bword\b`).
fn contains_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(start, _)| {
        let before = text[..start].chars().next_back();
        let after = text[start + word.len()..].chars().next();
        !before.is_some_and(is_word) && !after.is_some_and(is_word)
    })
}

/// The carrier a shipping method names ("" when not obvious).
pub fn carrier_for(shipping_method: &str) -> &'static str {
    let method = shipping_method.to_lowercase();
    CARRIERS
        .iter()
        .find(|(word, _)| contains_word(&method, word))
        .map_or("", |(_, carrier)| carrier)
}

/// A shipment row: id, carrier, tracking code, shipped, expected, delivered and returned.
type ShipmentRow = (
    i64,
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

/// Creates or updates the shipment of an order once it is shipped (sent, arrived or done on its market); nothing
/// before. Created with `shipped_at` (the order's `sent_at`, else now), the order's tracking code, the carrier its
/// shipping method names and `expected_by`; later calls fill only what is still blank (the seller's edits stay) and
/// set `delivered_at` the first time the order is seen arrived/done. Returns the shipment id, None when not shipped.
pub fn record_shipment(conn: &Connection, order_id: i64) -> Result<Option<i64>> {
    let (state, sent_at, tracking_code, method, max_days, tracked): (
        String,
        Option<String>,
        String,
        String,
        Option<i64>,
        bool,
    ) = conn.query_row(
        "SELECT state, sent_at, tracking_code, shipping_method, max_shipping_days, tracked \
         FROM \"order\" WHERE id = ?1",
        [order_id],
        |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        },
    )?;
    let state = OrderState::from_code(&state);
    if !state.is_some_and(OrderState::is_shipped) {
        return Ok(None);
    }
    let delivered = state.is_some_and(OrderState::is_delivered);
    let now = timestamp();
    let existing: Option<ShipmentRow> = conn
        .query_row(
            "SELECT id, carrier, tracking_code, shipped_at, expected_by, delivered_at, returned_at \
             FROM shipment WHERE order_id = ?1",
            [order_id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            },
        )
        .optional()?;
    let (
        id,
        mut carrier,
        mut tracking,
        mut shipped_at,
        mut expected,
        mut delivered_at,
        returned_at,
    ) = existing.unwrap_or((0, String::new(), String::new(), None, None, None, None));
    if shipped_at.is_none() {
        shipped_at = Some(
            sent_at
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| now.clone()),
        );
    }
    if !tracking_code.is_empty() && tracking.is_empty() {
        tracking = tracking_code;
    }
    if carrier.is_empty() {
        carrier = carrier_for(&method).to_owned();
    }
    if expected.is_none() {
        expected = expected_by(
            shipped_at.as_deref(),
            max_days,
            tracked || !tracking.is_empty(),
        )
        .map(|d| d.format("%Y-%m-%d").to_string());
    }
    if delivered && delivered_at.is_none() && returned_at.is_none() {
        delivered_at = Some(now);
    }
    if id == 0 {
        conn.execute(
            "INSERT INTO shipment(order_id, carrier, tracking_code, shipped_at, expected_by, delivered_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![order_id, carrier, tracking, shipped_at, expected, delivered_at],
        )?;
        Ok(Some(conn.last_insert_rowid()))
    } else {
        conn.execute(
            "UPDATE shipment SET carrier = ?2, tracking_code = ?3, shipped_at = ?4, expected_by = ?5, \
             delivered_at = ?6 WHERE id = ?1",
            params![id, carrier, tracking, shipped_at, expected, delivered_at],
        )?;
        Ok(Some(id))
    }
}

/// Today in Rome, for the deadline labels.
pub fn today() -> NaiveDate {
    Utc::now().with_timezone(&Rome).date_naive()
}
