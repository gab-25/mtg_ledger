//! Sale orders read from the markets: saving them with their lines, the commissions, the stock they take out of the
//! collection and the shipments they create (`services.save_order`, `extension._save_order`/`_save_fees`/`fees_wanted`).

pub mod query;
pub mod ship;
pub mod shipments;
pub mod stock;

use chrono::{Duration, Utc};
use rusqlite::{named_params, params, Connection, OptionalExtension};

use crate::collection::timestamp;
use crate::domain::{Market, OrderState};
use crate::Result;

/// Orders whose commission is read in one sync.
pub const FEES_CAP: usize = 20;
/// An order paid longer ago than this (days) is no longer asked for its commission (Cardmarket posts it when the
/// order is sent).
pub const FEES_MAX_AGE_DAYS: i64 = 60;

/// The order columns a report sets. `None` in the optional-by-nature fields (email, phone, packing number, CT Zero,
/// created at, fee, net) leaves what is stored: a market that does not know a commission never clears one learned
/// elsewhere. Money in cents.
#[derive(Clone, Debug)]
pub struct OrderFields {
    pub code: String,
    pub state: String,
    pub via_cardtrader_zero: Option<bool>,
    pub buyer_username: String,
    pub buyer_name: String,
    pub buyer_email: Option<String>,
    pub buyer_phone: Option<String>,
    pub ship_name: String,
    pub ship_street: String,
    pub ship_zip: String,
    pub ship_city: String,
    pub ship_province: String,
    pub ship_country: String,
    pub ship_country_code: String,
    pub ship_note: String,
    pub shipping_method: String,
    pub tracked: bool,
    pub tracking_code: String,
    pub packing_number: Option<i64>,
    pub size: i64,
    pub paid_at: Option<String>,
    pub sent_at: Option<String>,
    pub created_at: Option<String>,
    pub items_total_cents: Option<i64>,
    pub shipping_cost_cents: Option<i64>,
    pub market_fee_cents: Option<i64>,
    pub total_cents: Option<i64>,
    pub net_cents: Option<i64>,
    pub currency: String,
    pub raw: String,
}

impl Default for OrderFields {
    fn default() -> Self {
        OrderFields {
            code: String::new(),
            state: "paid".into(),
            via_cardtrader_zero: None,
            buyer_username: String::new(),
            buyer_name: String::new(),
            buyer_email: None,
            buyer_phone: None,
            ship_name: String::new(),
            ship_street: String::new(),
            ship_zip: String::new(),
            ship_city: String::new(),
            ship_province: String::new(),
            ship_country: String::new(),
            ship_country_code: String::new(),
            ship_note: String::new(),
            shipping_method: String::new(),
            tracked: false,
            tracking_code: String::new(),
            packing_number: None,
            size: 0,
            paid_at: None,
            sent_at: None,
            created_at: None,
            items_total_cents: None,
            shipping_cost_cents: None,
            market_fee_cents: None,
            total_cents: None,
            net_cents: None,
            currency: String::new(),
            raw: "{}".into(),
        }
    }
}

/// One line of an order. An empty `market_item_id` becomes `line-<position>`; a missing or zero quantity is 1.
#[derive(Clone, Debug, Default)]
pub struct OrderLine {
    pub market_item_id: String,
    pub market_listing_id: String,
    pub name: String,
    pub expansion: String,
    pub quantity: Option<i64>,
    pub price_cents: Option<i64>,
    pub condition: String,
    pub language: String,
    pub foil: bool,
}

fn clip(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

/// Runs `f` in a savepoint: all of it or nothing, also inside the caller's transaction.
fn atomically<T>(conn: &Connection, f: impl FnOnce() -> Result<T>) -> Result<T> {
    conn.execute_batch("SAVEPOINT orders_save")?;
    match f() {
        Ok(v) => {
            conn.execute_batch("RELEASE orders_save")?;
            Ok(v)
        }
        Err(e) => {
            conn.execute_batch("ROLLBACK TO orders_save; RELEASE orders_save")?;
            Err(e)
        }
    }
}

/// Creates or updates the order `market_order_id` of `market` with its lines, takes the sold copies out of the
/// stock once, and records its shipment once it is shipped. Returns `(order id, created)`.
pub fn save_order(
    conn: &Connection,
    market: Market,
    market_order_id: &str,
    fields: &OrderFields,
    lines: &[OrderLine],
) -> Result<(i64, bool)> {
    atomically(conn, || {
        let existing: Option<i64> = conn
            .query_row(
                "SELECT id FROM \"order\" WHERE market = ?1 AND market_order_id = ?2",
                params![market.code(), market_order_id],
                |r| r.get(0),
            )
            .optional()?;
        let created = existing.is_none();
        conn.execute(
            "INSERT INTO \"order\"(market, market_order_id, code, state, via_cardtrader_zero, buyer_username, \
             buyer_name, buyer_email, buyer_phone, ship_name, ship_street, ship_zip, ship_city, ship_province, \
             ship_country, ship_country_code, ship_note, shipping_method, tracked, tracking_code, packing_number, \
             size, items_total_cents, shipping_cost_cents, market_fee_cents, total_cents, net_cents, currency, \
             paid_at, sent_at, created_at, raw, updated_at) \
             VALUES (:market, :id, :code, :state, COALESCE(:ct0, 0), :buyer_username, :buyer_name, \
             COALESCE(:email, ''), COALESCE(:phone, ''), :ship_name, :ship_street, :ship_zip, :ship_city, \
             :ship_province, :ship_country, :ship_country_code, :ship_note, :shipping_method, :tracked, \
             :tracking_code, :packing_number, :size, :items_total, :shipping_cost, :fee, :total, :net, \
             :currency, :paid_at, :sent_at, :created_at, :raw, :now) \
             ON CONFLICT(market, market_order_id) DO UPDATE SET code = :code, state = :state, \
             via_cardtrader_zero = COALESCE(:ct0, via_cardtrader_zero), buyer_username = :buyer_username, \
             buyer_name = :buyer_name, buyer_email = COALESCE(:email, buyer_email), \
             buyer_phone = COALESCE(:phone, buyer_phone), ship_name = :ship_name, ship_street = :ship_street, \
             ship_zip = :ship_zip, ship_city = :ship_city, ship_province = :ship_province, \
             ship_country = :ship_country, ship_country_code = :ship_country_code, ship_note = :ship_note, \
             shipping_method = :shipping_method, tracked = :tracked, tracking_code = :tracking_code, \
             packing_number = COALESCE(:packing_number, packing_number), size = :size, \
             items_total_cents = :items_total, shipping_cost_cents = :shipping_cost, \
             market_fee_cents = COALESCE(:fee, market_fee_cents), total_cents = :total, \
             net_cents = COALESCE(:net, net_cents), currency = :currency, paid_at = :paid_at, \
             sent_at = :sent_at, created_at = COALESCE(:created_at, created_at), raw = :raw, updated_at = :now",
            named_params! {
                ":market": market.code(), ":id": market_order_id, ":code": fields.code, ":state": fields.state,
                ":ct0": fields.via_cardtrader_zero, ":buyer_username": fields.buyer_username,
                ":buyer_name": fields.buyer_name, ":email": fields.buyer_email, ":phone": fields.buyer_phone,
                ":ship_name": fields.ship_name, ":ship_street": fields.ship_street, ":ship_zip": fields.ship_zip,
                ":ship_city": fields.ship_city, ":ship_province": fields.ship_province,
                ":ship_country": fields.ship_country, ":ship_country_code": fields.ship_country_code,
                ":ship_note": fields.ship_note, ":shipping_method": fields.shipping_method,
                ":tracked": fields.tracked, ":tracking_code": fields.tracking_code,
                ":packing_number": fields.packing_number, ":size": fields.size,
                ":items_total": fields.items_total_cents, ":shipping_cost": fields.shipping_cost_cents,
                ":fee": fields.market_fee_cents, ":total": fields.total_cents, ":net": fields.net_cents,
                ":currency": fields.currency, ":paid_at": fields.paid_at, ":sent_at": fields.sent_at,
                ":created_at": fields.created_at, ":raw": fields.raw, ":now": timestamp(),
            },
        )?;
        let order_id: i64 = conn.query_row(
            "SELECT id FROM \"order\" WHERE market = ?1 AND market_order_id = ?2",
            params![market.code(), market_order_id],
            |r| r.get(0),
        )?;
        save_lines(conn, order_id, market, lines)?;
        let (state, via_zero, applied): (String, bool, bool) = conn.query_row(
            "SELECT state, via_cardtrader_zero, stock_applied FROM \"order\" WHERE id = ?1",
            [order_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        if !applied && stock::decrements_stock(&state, via_zero) {
            stock::apply_stock(conn, order_id)?;
        }
        shipments::record_shipment(conn, order_id)?;
        Ok((order_id, created))
    })
}

/// Creates or updates the lines (by market item id); a line is tied to the listing of its market id, none when that
/// listing is gone.
fn save_lines(conn: &Connection, order_id: i64, market: Market, lines: &[OrderLine]) -> Result<()> {
    for (position, line) in lines.iter().enumerate() {
        let item_id = if line.market_item_id.is_empty() {
            format!("line-{}", position + 1)
        } else {
            line.market_item_id.clone()
        };
        let listing: Option<i64> = if line.market_listing_id.is_empty() {
            None
        } else {
            conn.query_row(
                "SELECT id FROM listing WHERE market = ?1 AND market_listing_id = ?2 ORDER BY id LIMIT 1",
                params![market.code(), line.market_listing_id],
                |r| r.get(0),
            )
            .optional()?
        };
        let quantity = line.quantity.filter(|q| *q != 0).unwrap_or(1).max(0);
        conn.execute(
            "INSERT INTO order_item(order_id, market_item_id, market_listing_id, listing_id, name, expansion, \
             quantity, price_cents, condition, language, foil) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) \
             ON CONFLICT(order_id, market_item_id) WHERE market_item_id <> '' DO UPDATE SET \
             market_listing_id = ?3, listing_id = ?4, name = ?5, expansion = ?6, quantity = ?7, price_cents = ?8, \
             condition = ?9, language = ?10, foil = ?11",
            params![
                order_id,
                item_id,
                line.market_listing_id,
                listing,
                clip(&line.name, 200),
                clip(&line.expansion, 200),
                quantity,
                line.price_cents,
                clip(&line.condition, 40),
                clip(&line.language, 10),
                line.foil,
            ],
        )?;
    }
    Ok(())
}

/// The market order ids of the shipped Cardmarket orders still without a commission (the order page has none: the
/// agent reads it from Cardmarket's transactions), paid in the last `FEES_MAX_AGE_DAYS`, newest first (an order that
/// never gets one, e.g. refunded after sending, cannot block the newer ones), at most `FEES_CAP`. Empty on
/// CardTrader, whose orders carry their fee.
pub fn fees_wanted(conn: &Connection, market: Market) -> Result<Vec<String>> {
    if market != Market::Cardmarket {
        return Ok(Vec::new());
    }
    let cutoff = (Utc::now() - Duration::days(FEES_MAX_AGE_DAYS))
        .to_rfc3339_opts(chrono::SecondsFormat::Micros, false);
    let shipped: Vec<&str> = OrderState::SHIPPED_STATES
        .iter()
        .map(|s| s.code())
        .collect();
    let mut stmt = conn.prepare(
        "SELECT market_order_id FROM \"order\" WHERE market = ?1 AND market_fee_cents IS NULL \
         AND state IN (?2, ?3, ?4) AND paid_at >= ?5 ORDER BY paid_at DESC, id DESC LIMIT ?6",
    )?;
    let ids = stmt
        .query_map(
            params![
                market.code(),
                shipped[0],
                shipped[1],
                shipped[2],
                cutoff,
                FEES_CAP
            ],
            |r| r.get(0),
        )?
        .collect::<std::result::Result<Vec<String>, _>>()?;
    Ok(ids)
}

/// Stores the commissions read (`(market order id, cents)`) on the orders of `market`, with net = total - fee when
/// the total is known; unknown orders are ignored.
pub fn save_fees(conn: &Connection, market: Market, fees: &[(String, i64)]) -> Result<()> {
    for (order_id, fee) in fees {
        conn.execute(
            "UPDATE \"order\" SET market_fee_cents = ?3, \
             net_cents = CASE WHEN total_cents IS NOT NULL THEN total_cents - ?3 ELSE net_cents END, \
             updated_at = ?4 WHERE market = ?1 AND market_order_id = ?2",
            params![market.code(), order_id, fee, timestamp()],
        )?;
    }
    Ok(())
}
