//! Catalog search: the words of `q` matched against the start of the words of a printing's name, set codes and
//! collector numbers, results by relevance; a typo-tolerant fallback on pg_trgm-style trigram similarity.

use std::collections::{HashMap, HashSet};

use rusqlite::types::Value;
use rusqlite::Connection;

use crate::text::{normalize_number, number_key, search_text};
use crate::Result;

/// Minimum word similarity of every query word to the name in the typo-tolerant fallback.
pub const FUZZY_THRESHOLD: f32 = 0.4;
/// Minimum similarity of `q` to a printing name for "Did you mean".
pub const SUGGESTION_THRESHOLD: f32 = 0.3;
pub const PAGE_SIZE: usize = 50;
/// Terms of `q` that count: more would only deepen the SQL expression for nothing.
const MAX_TERMS: usize = 20;

pub const KINDS: [&str; 2] = ["card", "sealed"];
const ORDERINGS: [&str; 5] = ["name", "year", "stock", "sold", "price"];

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CatalogFilter {
    /// Exact set code, lower case.
    pub set: String,
    /// Canonical collector number (see `normalize_number`).
    pub number: String,
    /// `card`, `sealed` or empty.
    pub kind: String,
    pub category: String,
    /// The `rarity` parameter as given (trimmed), echoed back in the response.
    pub rarity: String,
    /// The values of `rarity`, any of them.
    pub rarities: Vec<String>,
    pub owned: bool,
    pub year: (Option<i32>, Option<i32>),
    pub stock: (Option<i64>, Option<i64>),
    pub sold: (Option<i64>, Option<i64>),
    /// The EUR price, in cents (`price_min`/`price_max` are euros, decimals allowed).
    pub price: (Option<i64>, Option<i64>),
    /// `name`, `year`, `stock`, `sold`, `price`, optionally with a leading `-`; empty when absent or unknown.
    pub ordering: String,
    /// Whether any column filter parameter was given, even an unreadable one.
    pub column_params: bool,
}

/// An integer bound from a decimal string: `round_up` for a lower bound, down for an upper one. Unreadable: None.
fn bound(value: Option<&String>, round_up: bool) -> Option<i64> {
    let text = value?.trim();
    if let Ok(n) = text.parse::<i64>() {
        return Some(n);
    }
    let f: f64 = text.parse().ok()?;
    if !f.is_finite() || f.abs() > 1e15 {
        return None;
    }
    Some(if round_up { f.ceil() } else { f.floor() } as i64)
}

/// A bound in cents from euros ("0.5" -> 50): `round_up` for a lower bound, down for an upper one. Unreadable: None.
fn cents_bound(value: Option<&String>, round_up: bool) -> Option<i64> {
    let f: f64 = value?.trim().parse().ok()?;
    if !f.is_finite() || f.abs() > 1e13 {
        return None;
    }
    // Rounded to a thousandth of a cent first, so "0.29" is 29 cents and not 28.999….
    let cents = (f * 100_000.0).round() / 1000.0;
    Some(if round_up {
        cents.ceil()
    } else {
        cents.floor()
    } as i64)
}

fn range(params: &HashMap<String, String>, name: &str) -> (Option<i64>, Option<i64>) {
    (
        bound(params.get(&format!("{name}_min")), true),
        bound(params.get(&format!("{name}_max")), false),
    )
}

fn narrow(r: (Option<i64>, Option<i64>)) -> (Option<i32>, Option<i32>) {
    let f = |v: i64| i32::try_from(v).ok();
    (r.0.and_then(f), r.1.and_then(f))
}

impl CatalogFilter {
    /// Reads the filter parameters; a value that cannot be read is ignored.
    pub fn from_query(params: &HashMap<String, String>) -> CatalogFilter {
        let get = |k: &str| params.get(k).map(|v| v.trim()).unwrap_or("");
        let kind = get("kind");
        let ordering = get("ordering");
        let ordering_name = ordering.strip_prefix('-').unwrap_or(ordering);
        let rarity = get("rarity").to_owned();
        let column_params = ["year", "stock", "sold", "price"]
            .iter()
            .flat_map(|n| [format!("{n}_min"), format!("{n}_max")])
            .chain(["rarity".to_owned()])
            .any(|k| !get(&k).is_empty());
        CatalogFilter {
            set: get("set").to_lowercase(),
            number: normalize_number(get("number")),
            kind: if KINDS.contains(&kind) { kind } else { "" }.to_owned(),
            category: get("category").to_owned(),
            rarities: rarity
                .split(',')
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_owned)
                .collect(),
            rarity,
            owned: params.get("owned").map(String::as_str) == Some("1"),
            year: narrow(range(params, "year")),
            stock: range(params, "stock"),
            sold: range(params, "sold"),
            price: (
                cents_bound(params.get("price_min"), true),
                cents_bound(params.get("price_max"), false),
            ),
            ordering: if ORDERINGS.contains(&ordering_name) {
                ordering.to_owned()
            } else {
                String::new()
            },
            column_params,
        }
    }

    /// No filter at all (the ordering is not a filter).
    pub fn is_empty(&self) -> bool {
        self.set.is_empty()
            && self.number.is_empty()
            && self.kind.is_empty()
            && self.category.is_empty()
            && !self.owned
            && !self.column_params
    }
}

// ---- trigrams (pg_trgm semantics) ----

type Trigram = [char; 3];

/// Words of a string as pg_trgm sees them: runs of alphanumerics, lower case.
fn trigram_words(s: &str) -> impl Iterator<Item = String> + '_ {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
}

/// The trigrams of the string in text order, duplicates kept: each word padded with two spaces before, one after.
fn trigram_sequence(s: &str) -> Vec<Trigram> {
    let mut out = Vec::new();
    for word in trigram_words(s) {
        let padded: Vec<char> = "  ".chars().chain(word.chars()).chain([' ']).collect();
        out.extend(padded.windows(3).map(|w| [w[0], w[1], w[2]]));
    }
    out
}

fn trigram_set(s: &str) -> HashSet<Trigram> {
    trigram_sequence(s).into_iter().collect()
}

/// pg_trgm `similarity`: shared trigrams over all trigrams, as sets.
pub fn similarity(a: &str, b: &str) -> f32 {
    let (a, b) = (trigram_set(a), trigram_set(b));
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let shared = a.intersection(&b).count();
    shared as f32 / (a.len() + b.len() - shared) as f32
}

/// pg_trgm `word_similarity`: the greatest similarity between the trigrams of `word` and any continuous extent of
/// the ordered trigrams of `text`.
pub fn word_similarity(word: &str, text: &str) -> f32 {
    let wanted: Vec<Trigram> = trigram_set(word).into_iter().collect();
    let sequence = trigram_sequence(text);
    if wanted.is_empty() || sequence.is_empty() {
        return 0.0;
    }
    let index: HashMap<Trigram, usize> = wanted.iter().enumerate().map(|(i, t)| (*t, i)).collect();
    let slots: Vec<Option<usize>> = sequence.iter().map(|t| index.get(t).copied()).collect();
    let mut best = 0.0f32;
    let mut seen = vec![false; wanted.len()];
    for lower in 0..slots.len() {
        if slots[lower].is_none() {
            continue; // an extent that starts on an unmatched trigram is never the best one
        }
        seen.fill(false);
        let mut matched = 0usize;
        for (upper, slot) in slots.iter().enumerate().skip(lower) {
            if let Some(i) = *slot {
                if !seen[i] {
                    seen[i] = true;
                    matched += 1;
                }
            }
            if matched == 0 {
                continue;
            }
            let length = upper - lower + 1;
            let value = matched as f32 / (wanted.len() + length - matched) as f32;
            if value > best {
                best = value;
            }
        }
    }
    best
}

// ---- query ----

struct Term {
    /// The set this term names (a token that is a set code).
    set: Option<String>,
    words: Vec<String>,
}

struct Query {
    terms: Vec<Term>,
    set_codes: Vec<String>,
}

impl Query {
    fn parse(conn: &Connection, q: &str) -> Result<Query> {
        let lower = q.to_lowercase();
        let mut tokens: Vec<&str> = Vec::new();
        for t in lower.split_whitespace() {
            if !tokens.contains(&t) && tokens.len() < MAX_TERMS {
                tokens.push(t);
            }
        }
        let normalized: Vec<String> = tokens.iter().map(|t| search_text(t)).collect();
        let mut candidates: Vec<String> = tokens.iter().map(|t| (*t).to_owned()).collect();
        candidates.extend(
            normalized
                .iter()
                .flat_map(|n| n.split(' ').map(str::to_owned)),
        );
        candidates.retain(|c| !c.is_empty());
        candidates.sort();
        candidates.dedup();
        let mut codes: HashSet<String> = HashSet::new();
        if !candidates.is_empty() {
            let marks = vec!["?"; candidates.len()].join(",");
            let mut stmt = conn.prepare(&format!(
                "SELECT code FROM expansion WHERE code IN ({marks})"
            ))?;
            let rows = stmt.query_map(rusqlite::params_from_iter(candidates.iter()), |r| {
                r.get::<_, String>(0)
            })?;
            for code in rows {
                codes.insert(code?);
            }
        }
        let mut terms = Vec::new();
        for (token, norm) in tokens.iter().zip(&normalized) {
            let words: Vec<String> = norm
                .split(' ')
                .filter(|w| !w.is_empty())
                .map(str::to_owned)
                .collect();
            if codes.contains(*token) {
                terms.push(Term {
                    set: Some((*token).to_owned()),
                    words,
                });
            } else {
                for w in words {
                    terms.push(Term {
                        set: codes.get(&w).cloned(),
                        words: vec![w],
                    });
                }
            }
        }
        let mut seen = HashSet::new();
        terms.retain(|t: &Term| seen.insert((t.set.clone(), t.words.clone())));
        terms.truncate(MAX_TERMS);
        let mut set_codes: Vec<String> = terms.iter().filter_map(|t| t.set.clone()).collect();
        set_codes.sort();
        set_codes.dedup();
        Ok(Query { terms, set_codes })
    }

    fn words(&self) -> Vec<&str> {
        self.terms
            .iter()
            .flat_map(|t| t.words.iter().map(String::as_str))
            .collect()
    }

    /// The collector number a term stands for: a lone numeric word, when `q` also names a set.
    fn number(&self, words: &[String]) -> Option<String> {
        if self.set_codes.is_empty() || words.len() != 1 {
            return None;
        }
        let w = words[0].as_bytes();
        let digits = w.iter().take_while(|b| b.is_ascii_digit()).count();
        let numeric = digits > 0
            && (w.len() == digits || (w.len() == digits + 1 && w[digits].is_ascii_lowercase()));
        if !numeric {
            return None;
        }
        Some(number_key(&words[0])).filter(|n| !n.is_empty())
    }
}

// ---- SQL ----

#[derive(Clone, Default)]
struct Where {
    clauses: Vec<String>,
    params: Vec<Value>,
}

impl Where {
    fn add(&mut self, clause: impl Into<String>, params: impl IntoIterator<Item = Value>) {
        self.clauses.push(clause.into());
        self.params.extend(params);
    }
}

fn text(s: &str) -> Value {
    Value::Text(s.to_owned())
}

fn in_list(column: &str, values: &[String]) -> (String, Vec<Value>) {
    let marks = vec!["?"; values.len()].join(",");
    (
        format!("{column} IN ({marks})"),
        values.iter().map(|v| text(v)).collect(),
    )
}

/// The copies owned of the printing `p`: the sum of its items' quantities, NULL without any.
const OWNED_QTY: &str =
    "(SELECT SUM(ci.quantity) FROM collection_item ci WHERE ci.printing_id = p.id HAVING SUM(ci.quantity) > 0)";

/// Days the `sold` column looks back.
pub const SOLD_DAYS: i64 = 30;

/// The copies of the printing `p` sold in the last `SOLD_DAYS` days (order item, listing, item, printing; canceled
/// and closed orders left out, the payment date or else the creation date counts), 0 when none. Only embedded
/// where `sold` is filtered or ordered on; the page's values come from `api::catalog`.
pub fn sold_30d_sql() -> String {
    let since =
        (chrono::Utc::now() - chrono::Duration::days(SOLD_DAYS)).format("%Y-%m-%d %H:%M:%S");
    format!(
        "(SELECT COALESCE(SUM(oi.quantity), 0) FROM collection_item ci \
           JOIN listing l ON l.item_id = ci.id JOIN order_item oi ON oi.listing_id = l.id \
           JOIN \"order\" o ON o.id = oi.order_id \
          WHERE ci.printing_id = p.id AND o.state NOT IN ('canceled', 'closed') \
            AND datetime(COALESCE(o.paid_at, o.created_at)) >= '{since}')"
    )
}

/// Filters of `CatalogFilter`.
fn filter_clauses(filter: &CatalogFilter) -> Where {
    let mut w = Where::default();
    let year = "CAST(substr(e.released_at, 1, 4) AS INTEGER)";
    if !filter.set.is_empty() {
        w.add("p.expansion_code = ?", [text(&filter.set)]);
    }
    if !filter.number.is_empty() {
        w.add(
            "p.number_key = ? AND p.number != ''",
            [text(&number_key(&filter.number))],
        );
    }
    if !filter.kind.is_empty() {
        w.add("p.kind = ?", [text(&filter.kind)]);
    }
    if !filter.category.is_empty() {
        w.add("p.category = ?", [text(&filter.category)]);
    }
    if !filter.rarities.is_empty() {
        let (clause, params) = in_list("p.rarity", &filter.rarities);
        w.add(clause, params);
    }
    if filter.owned {
        w.add(
            "p.id IN (SELECT printing_id FROM collection_item GROUP BY printing_id HAVING SUM(quantity) > 0)",
            [],
        );
    }
    if let Some(low) = filter.stock.0 {
        w.add(format!("{OWNED_QTY} >= ?"), [Value::Integer(low)]);
    }
    if let Some(high) = filter.stock.1 {
        w.add(format!("{OWNED_QTY} <= ?"), [Value::Integer(high)]);
    }
    if let Some(low) = filter.year.0 {
        w.add(format!("{year} >= ?"), [Value::Integer(low.into())]);
    }
    if let Some(high) = filter.year.1 {
        w.add(format!("{year} <= ?"), [Value::Integer(high.into())]);
    }
    if let Some(low) = filter.sold.0 {
        w.add(format!("{} >= ?", sold_30d_sql()), [Value::Integer(low)]);
    }
    if let Some(high) = filter.sold.1 {
        w.add(format!("{} <= ?", sold_30d_sql()), [Value::Integer(high)]);
    }
    if let Some(low) = filter.price.0 {
        w.add("p.price_eur_cents >= ?", [Value::Integer(low)]);
    }
    if let Some(high) = filter.price.1 {
        w.add("p.price_eur_cents <= ?", [Value::Integer(high)]);
    }
    w
}

const TIE_BREAKS: &str = "(p.kind = 'sealed'), (e.released_at IS NULL), e.released_at DESC, \
                          p.name COLLATE NOCASE, p.name, p.id";

/// SQL order for an explicit `ordering`.
fn ordering_sql(ordering: &str) -> String {
    let descending = ordering.starts_with('-');
    match ordering.trim_start_matches('-') {
        "name" => format!(
            "p.name COLLATE NOCASE {dir}, p.name {dir}, p.expansion_code, p.id",
            dir = if descending { "DESC" } else { "ASC" }
        ),
        "year" => format!(
            "(e.released_at IS NULL), e.released_at {dir}, p.name COLLATE NOCASE, p.name, p.expansion_code, p.id",
            dir = if descending { "ASC" } else { "DESC" }
        ),
        "stock" => format!(
            "{OWNED_QTY} {} NULLS LAST, p.id",
            if descending { "DESC" } else { "ASC" }
        ),
        "price" => format!(
            "p.price_eur_cents {} NULLS LAST, p.id",
            if descending { "DESC" } else { "ASC" }
        ),
        _ => format!(
            "{} {}, p.id",
            sold_30d_sql(),
            if descending { "DESC" } else { "ASC" }
        ),
    }
}

const FROM: &str = " FROM printing p JOIN expansion e ON e.code = p.expansion_code";

fn where_sql(w: &Where) -> String {
    if w.clauses.is_empty() {
        return String::new();
    }
    let all = w
        .clauses
        .iter()
        .map(|c| format!("({c})"))
        .collect::<Vec<_>>();
    format!(" WHERE {}", all.join(" AND "))
}

fn count(conn: &Connection, w: &Where) -> Result<usize> {
    let sql = format!("SELECT COUNT(*){FROM}{}", where_sql(w));
    let n: i64 = conn.query_row(&sql, rusqlite::params_from_iter(w.params.iter()), |r| {
        r.get(0)
    })?;
    Ok(n as usize)
}

/// The ids (and, with `with_text`, the search texts) of the matching rows in `order_by`; `window` is
/// (offset, limit).
fn select(
    conn: &Connection,
    w: &Where,
    order_by: &str,
    mut order_params: Vec<Value>,
    window: Option<(usize, usize)>,
    with_text: bool,
) -> Result<Vec<(String, String)>> {
    let column = if with_text { "p.search_text" } else { "''" };
    let mut sql = format!("SELECT p.id, {column}{FROM}{}", where_sql(w));
    sql.push_str(" ORDER BY ");
    sql.push_str(order_by);
    if let Some((offset, limit)) = window {
        sql.push_str(&format!(" LIMIT {limit} OFFSET {offset}"));
    }
    let mut params = w.params.clone();
    params.append(&mut order_params);
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(rusqlite::params_from_iter(params.iter()), |r| {
        Ok((r.get(0)?, r.get(1)?))
    })?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

fn term_condition(query: &Query, term: &Term) -> (String, Vec<Value>) {
    let mut params = Vec::new();
    let mut cond = if term.words.is_empty() {
        "0".to_owned()
    } else {
        let parts: Vec<String> = term
            .words
            .iter()
            .map(|w| {
                params.push(text(&format!("% {w}%")));
                "(' ' || p.search_text) LIKE ?".to_owned()
            })
            .collect();
        parts.join(" AND ")
    };
    if let Some(set) = &term.set {
        cond = format!("({cond}) OR p.expansion_code = ?");
        params.push(text(set));
    }
    if let Some(number) = query.number(&term.words) {
        let (set_clause, set_params) = in_list("p.expansion_code", &query.set_codes);
        cond = format!("({cond}) OR (p.number_key = ? AND {set_clause})");
        params.push(text(&number));
        params.extend(set_params);
    }
    (cond, params)
}

/// One page of a search: the ids of the page, the total count and the page actually served.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub ids: Vec<String>,
    pub count: usize,
    pub page: usize,
    pub num_pages: usize,
}

/// One page of `total` items with `Paginator.get_page` semantics: a page that is not a number gives the first, one
/// out of range (below 1 included) the last. Returns (page, num_pages).
pub fn page_of(param: Option<&str>, total: usize, per_page: usize) -> (usize, usize) {
    let num_pages = total.div_ceil(per_page).max(1);
    let page = match param.map(str::trim).map(str::parse::<i64>) {
        Some(Ok(n)) if n >= 1 && n as u64 <= num_pages as u64 => n as usize,
        Some(Ok(_)) => num_pages,
        _ => 1,
    };
    (page, num_pages)
}

/// Which part of the result to return: all of it, or the page named by the `page` parameter.
#[derive(Clone, Copy)]
enum Window<'a> {
    All,
    Page(Option<&'a str>),
}

/// The rows of `w` in order, counted and cut with LIMIT/OFFSET.
fn paged(
    conn: &Connection,
    w: &Where,
    order: &str,
    order_params: Vec<Value>,
    window: Window,
) -> Result<Found> {
    match window {
        Window::All => {
            let ids: Vec<String> = select(conn, w, order, order_params, None, false)?
                .into_iter()
                .map(|(id, _)| id)
                .collect();
            Ok(Found {
                count: ids.len(),
                ids,
                page: 1,
                num_pages: 1,
            })
        }
        Window::Page(param) => {
            let total = count(conn, w)?;
            let (page, num_pages) = page_of(param, total, PAGE_SIZE);
            let rows = select(
                conn,
                w,
                order,
                order_params,
                Some(((page - 1) * PAGE_SIZE, PAGE_SIZE)),
                false,
            )?;
            let ids = rows.into_iter().map(|(id, _)| id).collect();
            Ok(Found {
                ids,
                count: total,
                page,
                num_pages,
            })
        }
    }
}

/// The ids of every printing matching `q` and `filter`: by relevance, or by `filter.ordering` when it is set; with
/// no `q`, by name (any filter) or latest releases first.
pub fn search(conn: &Connection, q: &str, filter: &CatalogFilter) -> Result<Vec<String>> {
    Ok(search_in(conn, q, filter, Window::All)?.ids)
}

/// Like `search`, but only the page named by the `page` parameter (counted and cut in SQL).
pub fn search_page(
    conn: &Connection,
    q: &str,
    filter: &CatalogFilter,
    page: Option<&str>,
) -> Result<Found> {
    search_in(conn, q, filter, Window::Page(page))
}

fn search_in(conn: &Connection, q: &str, filter: &CatalogFilter, window: Window) -> Result<Found> {
    let q = q.trim();
    let base = filter_clauses(filter);
    let explicit = (!filter.ordering.is_empty()).then(|| ordering_sql(&filter.ordering));
    if q.is_empty() {
        let order = explicit.unwrap_or_else(|| {
            if filter.is_empty() {
                "(e.released_at IS NULL), e.released_at DESC, p.name COLLATE NOCASE, p.name, p.expansion_code, p.id"
                    .to_owned()
            } else {
                "p.name COLLATE NOCASE, p.name, p.expansion_code, p.id".to_owned()
            }
        });
        return paged(conn, &base, &order, vec![], window);
    }

    let query = Query::parse(conn, q)?;
    let phrase = query.words().join(" ");
    let (order, order_params) = match explicit {
        Some(order) => (order, vec![]),
        None => (
            format!(
                "CASE WHEN p.search_text = ? THEN 0 WHEN p.search_text LIKE ? THEN 1 ELSE 2 END, {TIE_BREAKS}"
            ),
            vec![text(&phrase), text(&format!("{phrase}%"))],
        ),
    };
    let mut exact = base.clone();
    for term in &query.terms {
        let (cond, params) = term_condition(&query, term);
        exact.add(cond, params);
    }
    let found = paged(conn, &exact, &order, order_params.clone(), window)?;
    if query.terms.is_empty() || found.count > 0 {
        return Ok(found);
    }
    let ids = fuzzy(conn, &query, base, filter, &order, order_params)?;
    let count = ids.len();
    Ok(match window {
        Window::All => Found {
            ids,
            count,
            page: 1,
            num_pages: 1,
        },
        Window::Page(param) => {
            let (page, num_pages) = page_of(param, count, PAGE_SIZE);
            let start = (page - 1) * PAGE_SIZE;
            let ids = ids.into_iter().skip(start).take(PAGE_SIZE).collect();
            Found {
                ids,
                count,
                page,
                num_pages,
            }
        }
    })
}

/// Set codes and collector numbers as filters, every other word close to a word of the name: the closest words
/// first, then the name closest to those words.
fn fuzzy(
    conn: &Connection,
    query: &Query,
    mut w: Where,
    filter: &CatalogFilter,
    order: &str,
    order_params: Vec<Value>,
) -> Result<Vec<String>> {
    let mut words: Vec<&str> = Vec::new();
    for term in &query.terms {
        if let Some(set) = &term.set {
            w.add("p.expansion_code = ?", [text(set)]);
        } else if let Some(number) = query.number(&term.words) {
            w.add("p.number_key = ?", [text(&number)]);
        } else {
            words.extend(term.words.iter().map(String::as_str));
        }
    }
    if words.is_empty() {
        return Ok(vec![]);
    }
    let whole_phrase = words.join(" ");
    let rows = select(conn, &w, order, order_params, None, true)?;
    let mut cache: HashMap<&str, Option<(f32, f32)>> = HashMap::new();
    let mut scored = Vec::new();
    for (id, st) in &rows {
        let score = *cache.entry(st.as_str()).or_insert_with(|| {
            let sims: Vec<f32> = words.iter().map(|w| word_similarity(w, st)).collect();
            if sims.iter().all(|s| *s >= FUZZY_THRESHOLD) {
                Some((sims.iter().sum::<f32>(), similarity(&whole_phrase, st)))
            } else {
                None
            }
        });
        if let Some(score) = score {
            scored.push((id.clone(), score));
        }
    }
    if filter.ordering.is_empty() {
        // stable: ties keep the tie-break order of the query
        scored.sort_by(|a, b| {
            b.1 .0
                .partial_cmp(&a.1 .0)
                .unwrap()
                .then(b.1 .1.partial_cmp(&a.1 .1).unwrap())
        });
    }
    Ok(scored.into_iter().map(|(id, _)| id).collect())
}

/// The printing name closest to `q` (similarity on the normalised names), None when none is close enough.
pub fn suggestion(conn: &Connection, q: &str) -> Result<Option<String>> {
    let words = search_text(q);
    if words.is_empty() {
        return Ok(None);
    }
    let mut stmt = conn.prepare("SELECT DISTINCT name, search_text FROM printing")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut cache: HashMap<String, f32> = HashMap::new();
    let mut best: Option<(f32, String)> = None;
    for row in rows {
        let (name, st) = row?;
        let sim = *cache
            .entry(st.clone())
            .or_insert_with(|| similarity(&st, &words));
        if sim < SUGGESTION_THRESHOLD {
            continue;
        }
        let better = match &best {
            None => true,
            Some((s, n)) => sim > *s || (sim == *s && name < *n),
        };
        if better {
            best = Some((sim, name));
        }
    }
    Ok(best.map(|(_, name)| name))
}
