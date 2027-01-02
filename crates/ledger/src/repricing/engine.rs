//! The repricing engine: what price the user's rules give one listing. Pure (no database).
//!
//! Order of evaluation of one listing ([`evaluate`]):
//! 1. the first rule of kind price or over_time (in the order given) that applies to it (every condition
//!    matches, and its reference has a value) sets the candidate price; without one the price stays the
//!    current one (or the fallback when there is none: the listing's market price);
//! 2. every floor rule that applies raises it to its floor (the highest wins);
//! 3. hold_below_cost: never below the item's cost;
//! 4. the market minimum (CardTrader 0.01);
//! 5. rounding last, to the winning rule's step (else the seller's): to the nearest step, or up when a floor, the
//!    cost or the market minimum is binding, so the result never goes back under it. An ad-hoc reprice rounds
//!    toward its change instead ([`evaluate_toward`]).
//!
//! A price nothing set nor raised stays exactly the current one (never re-rounded).
//!
//! The arithmetic is exact, like Django's `Decimal`: prices are cents and an adjusted price
//! `base x (1 + pct/100) + abs` is kept as a [`Ratio`] until [`round_price`] turns it into cents.

use std::cmp::Ordering;

use rust_decimal::Decimal;
use serde_json::Value;

use crate::domain::{RuleKind, RuleReference};

/// The seller's step when nothing else says, in cents.
pub const DEFAULT_STEP_CENTS: i64 = 5;
/// The smallest price CardTrader takes, in cents.
pub const MINIMUM_PRICE_CENTS: i64 = 1;

/// Condition field -> the operators it takes.
pub const CONDITION_OPS: &[(&str, &[&str])] = &[
    ("rarity", &["in"]),
    ("condition", &["in"]),
    ("language", &["in"]),
    ("set", &["in"]),
    ("foil", &["eq"]),
    ("is_product", &["eq"]),
    ("cost_known", &["eq"]),
    ("market", &["gte", "lte", "between"]),
    ("listed_days", &["gte", "lte"]),
];

/// An exact fraction (`den` > 0), unreduced: prices as cents never overflow `i128` in these products.
#[derive(Debug, Clone, Copy)]
pub struct Ratio {
    num: i128,
    den: i128,
}

impl Ratio {
    pub fn new(num: i128, den: i128) -> Self {
        assert!(den != 0, "zero denominator");
        if den < 0 {
            Ratio {
                num: -num,
                den: -den,
            }
        } else {
            Ratio { num, den }
        }
    }

    pub fn cents(cents: i64) -> Self {
        Ratio {
            num: cents as i128,
            den: 1,
        }
    }
}

impl PartialEq for Ratio {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Ratio {}
impl PartialOrd for Ratio {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Ratio {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.num * other.den).cmp(&(other.num * self.den))
    }
}

/// The values a rule can start from; `None` when the listing has none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Refs {
    pub market: Option<i64>,
    pub cost: Option<i64>,
    pub current: Option<i64>,
}

impl Refs {
    pub fn get(&self, reference: RuleReference) -> Option<i64> {
        match reference {
            RuleReference::Market => self.market,
            RuleReference::Cost => self.cost,
            RuleReference::Current => self.current,
        }
    }
}

/// One enabled rule. `conditions`: `[{field, op, value}]` as stored in `repricing_rule.conditions`.
#[derive(Debug, Clone)]
pub struct Rule {
    pub id: i64,
    pub name: String,
    pub kind: RuleKind,
    pub conditions: Vec<Value>,
    pub reference: RuleReference,
    /// Hundredths of a percent: 12.50% is 1250.
    pub adjust_pct_hundredths: i64,
    pub adjust_abs_cents: i64,
    /// A step in cents; `None`: the seller's step.
    pub round_to: Option<i64>,
    pub interval_days: Option<i64>,
    /// Enabled and not a draft; [`evaluate`] skips the others.
    pub active: bool,
}

impl Rule {
    pub fn new(id: i64, name: &str, kind: RuleKind) -> Self {
        Rule {
            id,
            name: name.to_string(),
            kind,
            conditions: Vec::new(),
            reference: RuleReference::Market,
            adjust_pct_hundredths: 0,
            adjust_abs_cents: 0,
            round_to: None,
            interval_days: None,
            active: true,
        }
    }
}

/// What the rules can see of one listing (or of a listing to create, for a quote).
#[derive(Debug, Clone)]
pub struct Facts {
    pub rarity: String,
    pub condition: String,
    pub language: String,
    pub foil: bool,
    pub is_product: bool,
    pub set_code: String,
    pub refs: Refs,
    /// Days since `listed_at`, `None` when never published.
    pub listed_days: Option<i64>,
    /// Days since the last over-time step, `None` when never stepped.
    pub last_step_days: Option<i64>,
}

impl Facts {
    pub fn current(&self) -> Option<i64> {
        self.refs.current
    }

    pub fn cost(&self) -> Option<i64> {
        self.refs.cost
    }
}

/// The rule that set a price or raised it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleRef {
    pub id: i64,
    pub name: String,
}

impl From<&Rule> for RuleRef {
    fn from(r: &Rule) -> Self {
        RuleRef {
            id: r.id,
            name: r.name.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// `None`: no price (no current one and nothing set it).
    pub price: Option<i64>,
    /// The price/over_time rule that set the candidate.
    pub rule: Option<RuleRef>,
    /// The floor that raised it.
    pub floor_rule: Option<RuleRef>,
    /// A floor or hold_below_cost raised the candidate.
    pub blocked_by_floor: bool,
    pub held_at_cost: bool,
    /// An over-time step was taken.
    pub stepped: bool,
}

impl Outcome {
    fn none() -> Self {
        Outcome {
            price: None,
            rule: None,
            floor_rule: None,
            blocked_by_floor: false,
            held_at_cost: false,
            stepped: false,
        }
    }

    /// The new price when it differs from `current` by a cent or more, else `None`.
    pub fn moved(&self, current: Option<i64>) -> Option<i64> {
        let price = self.price?;
        if current == Some(price) {
            return None;
        }
        Some(price)
    }
}

/// `price` (a [`Ratio`] of cents) rounded to the nearest `step` (cents, half up); up to the step instead when
/// that falls under `minimum`. Returns cents. For non-negative prices; a `step` of 0 or less means 1 cent.
pub fn round_price(price: Ratio, step: i64, minimum: Option<Ratio>) -> i64 {
    round_price_toward(price, step, minimum, Rounding::Nearest)
}

/// Which way a price goes to its step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rounding {
    /// To the nearest step, half up.
    Nearest,
    /// Down to the step (a price lowered by hand).
    Down,
    /// Up to the step (a price raised by hand).
    Up,
}

/// [`round_price`] the `rounding` way; the `minimum` still wins.
pub fn round_price_toward(
    price: Ratio,
    step: i64,
    minimum: Option<Ratio>,
    rounding: Rounding,
) -> i64 {
    debug_assert!(price.num >= 0, "round_price takes non-negative prices");
    let step = step.max(1) as i128;
    let den = price.den * step;
    let mut rounded = match rounding {
        Rounding::Nearest => (2 * price.num + den).div_euclid(2 * den),
        Rounding::Down => price.num.div_euclid(den),
        Rounding::Up => -(-price.num).div_euclid(den),
    } * step;
    if let Some(min) = minimum {
        if Ratio::new(rounded, 1) < min {
            rounded = -(-min.num).div_euclid(min.den * step) * step;
        }
    }
    rounded as i64
}

/// `base x (1 + pct/100) + amount`, exact (pct in hundredths of a percent).
fn adjusted(base: i64, pct_hundredths: i64, amount_cents: i64) -> Ratio {
    Ratio::new(
        base as i128 * (10_000 + pct_hundredths as i128) + amount_cents as i128 * 10_000,
        10_000,
    )
}

// --- matching -----------------------------------------------------------------

/// A JSON number or string as an exact decimal; `None` when it is not one.
fn decimal(value: &Value) -> Option<Decimal> {
    let text = match value {
        Value::String(s) => s.trim().to_string(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    text.parse::<Decimal>()
        .ok()
        .or_else(|| Decimal::from_scientific(&text).ok())
}

/// Most decimal places a condition value may have.
const MAX_VALUE_SCALE: u32 = 6;

/// `value` x `unit` as an exact fraction; `None` when it is not a number or has too many decimal places.
fn scaled(value: &Value, unit: i128) -> Option<Ratio> {
    let d = decimal(value)?;
    // a huge scale would overflow the comparison: such a value does not match
    if d.scale() > MAX_VALUE_SCALE {
        return None;
    }
    Some(Ratio::new(
        d.mantissa() * unit,
        10i128.checked_pow(d.scale())?,
    ))
}

fn lower(value: &Value) -> String {
    match value {
        Value::String(s) => s.trim().to_lowercase(),
        other => other.to_string().trim().to_lowercase(),
    }
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// Whether one condition `{field, op, value}` holds for `facts`.
pub fn condition_matches(cond: &Value, facts: &Facts) -> bool {
    let (Some(name), Some(op)) = (cond["field"].as_str(), cond["op"].as_str()) else {
        return false;
    };
    let value = &cond["value"];
    if op == "in" {
        let actual = match name {
            "rarity" => &facts.rarity,
            "condition" => &facts.condition,
            "language" => &facts.language,
            "set" => &facts.set_code,
            _ => return false,
        };
        let actual = actual.trim().to_lowercase();
        return value
            .as_array()
            .is_some_and(|values| values.iter().any(|v| lower(v) == actual));
    }
    if op == "eq" {
        let actual = match name {
            "foil" => facts.foil,
            "is_product" => facts.is_product,
            "cost_known" => facts.cost().is_some(),
            _ => return false,
        };
        return actual == truthy(value);
    }
    let (actual, unit) = match name {
        "market" => match facts.refs.market {
            Some(m) => (m as i128, 100),
            None => return false,
        },
        // a listing never published has been listed 0 days
        "listed_days" => (facts.listed_days.unwrap_or(0) as i128, 1),
        _ => return false,
    };
    let actual = Ratio::new(actual, 1);
    match op {
        "between" => {
            let Some([low, high]) = value
                .as_array()
                .map(Vec::as_slice)
                .and_then(|v| <&[Value; 2]>::try_from(v).ok())
            else {
                return false;
            };
            match (scaled(low, unit), scaled(high, unit)) {
                (Some(low), Some(high)) => low <= actual && actual <= high,
                _ => false,
            }
        }
        "gte" => scaled(value, unit).is_some_and(|b| actual >= b),
        "lte" => scaled(value, unit).is_some_and(|b| actual <= b),
        _ => false,
    }
}

/// Every condition of the rule holds (none: any listing).
pub fn rule_matches(rule: &Rule, facts: &Facts) -> bool {
    rule.conditions.iter().all(|c| condition_matches(c, facts))
}

/// An over-time rule takes a step once listed for `interval_days`, then every `interval_days` after the last.
pub fn step_due(rule: &Rule, facts: &Facts) -> bool {
    let interval = rule.interval_days.unwrap_or(0);
    let Some(listed) = facts.listed_days else {
        return false;
    };
    if interval < 1 || listed < interval {
        return false;
    }
    facts.last_step_days.is_none_or(|last| last >= interval)
}

/// `(candidate, stepped)` a price/over_time rule gives `facts`, `None` when it cannot price it (no reference).
fn rule_price(rule: &Rule, facts: &Facts) -> Option<(Ratio, bool)> {
    if rule.kind == RuleKind::OverTime {
        let current = facts.current()?;
        if !step_due(rule, facts) {
            return Some((Ratio::cents(current), false));
        }
        return Some((
            adjusted(current, rule.adjust_pct_hundredths, rule.adjust_abs_cents),
            true,
        ));
    }
    let base = facts.refs.get(rule.reference)?;
    Some((
        adjusted(base, rule.adjust_pct_hundredths, rule.adjust_abs_cents),
        false,
    ))
}

fn floor_of(rule: &Rule, facts: &Facts) -> Option<Ratio> {
    let base = facts.refs.get(rule.reference)?;
    Some(adjusted(
        base,
        rule.adjust_pct_hundredths,
        rule.adjust_abs_cents,
    ))
}

// --- evaluation ---------------------------------------------------------------

/// The [`Outcome`] of the rules (in order; inactive ones are skipped) on `facts`.
///
/// `candidate`: a price set by hand (ad-hoc repricing): the price rules are skipped, floors and the rest apply.
/// `fallback`: the price when no rule sets one and there is no current price (the listing's market price).
pub fn evaluate(
    facts: &Facts,
    rules: &[Rule],
    default_step_cents: i64,
    hold_below_cost: bool,
    candidate: Option<Ratio>,
    fallback: Option<i64>,
) -> Outcome {
    evaluate_toward(
        facts,
        rules,
        default_step_cents,
        hold_below_cost,
        candidate,
        fallback,
        Rounding::Nearest,
    )
}

/// [`evaluate`] rounding the price the `rounding` way (an ad-hoc reprice rounds toward its change, so any change
/// moves the price by at least a step); a floor, the cost or the market minimum still rounds up.
pub fn evaluate_toward(
    facts: &Facts,
    rules: &[Rule],
    default_step_cents: i64,
    hold_below_cost: bool,
    candidate: Option<Ratio>,
    fallback: Option<i64>,
    rounding: Rounding,
) -> Outcome {
    let rules: Vec<&Rule> = rules.iter().filter(|r| r.active).collect();
    let current = facts.current();
    let (mut winner, mut stepped, mut touched) = (None::<&Rule>, false, false);
    let mut price = candidate;
    if price.is_some() {
        touched = true;
    } else {
        for rule in &rules {
            if rule.kind == RuleKind::Floor || !rule_matches(rule, facts) {
                continue;
            }
            let Some((found, step)) = rule_price(rule, facts) else {
                continue;
            };
            price = Some(found);
            stepped = step;
            winner = Some(rule);
            touched = rule.kind == RuleKind::Price || stepped;
            break;
        }
        if price.is_none() {
            price = current.map(Ratio::cents);
            if price.is_none() {
                if let Some(fb) = fallback {
                    price = Some(Ratio::cents(fb));
                    touched = true;
                }
            }
        }
    }
    let Some(price) = price else {
        return Outcome::none();
    };
    let mut outcome = Outcome {
        price: None,
        rule: winner.map(RuleRef::from),
        floor_rule: None,
        blocked_by_floor: false,
        held_at_cost: false,
        stepped,
    };

    let mut raised = price;
    for rule in &rules {
        if rule.kind != RuleKind::Floor || !rule_matches(rule, facts) {
            continue;
        }
        if let Some(floor) = floor_of(rule, facts) {
            if floor > raised {
                raised = floor;
                outcome.floor_rule = Some(RuleRef::from(*rule));
            }
        }
    }
    if let (true, Some(cost)) = (hold_below_cost, facts.cost()) {
        if raised < Ratio::cents(cost) {
            raised = Ratio::cents(cost);
            outcome.held_at_cost = true;
            outcome.floor_rule = None;
        }
    }
    outcome.blocked_by_floor = raised > price;
    let minimum = Ratio::cents(MINIMUM_PRICE_CENTS);
    if raised < minimum {
        raised = minimum;
    }
    let constrained = raised > price;
    if !touched && !constrained {
        outcome.price = current; // nothing set it nor raised it: left exactly as it is
        return outcome;
    }
    let step = winner
        .and_then(|w| w.round_to)
        .filter(|s| *s > 0)
        .unwrap_or(default_step_cents);
    outcome.price = Some(round_price_toward(
        raised,
        step,
        Some(if constrained { raised } else { minimum }),
        if constrained { Rounding::Up } else { rounding },
    ));
    outcome
}

/// `rules` (ordered) with `rule` at 1-based `position` (`None`: last), replacing the rule with id `replace_id`.
pub fn insert_rule(
    rules: &[Rule],
    rule: Rule,
    position: Option<usize>,
    replace_id: Option<i64>,
) -> Vec<Rule> {
    let mut rest: Vec<Rule> = rules
        .iter()
        .filter(|r| replace_id != Some(r.id))
        .cloned()
        .collect();
    let index = position.map_or(rest.len(), |p| p.saturating_sub(1).min(rest.len()));
    rest.insert(index, rule);
    rest
}
