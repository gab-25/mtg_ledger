//! `/api/scan/`: the camera scan flow (`ledger/api/scan.py` and its serializers). Recognition runs outside the async
//! threads and never while the database lock is held.

use std::collections::{HashMap, HashSet};

use axum::body::Bytes;
use axum::extract::{FromRequest, Multipart, Path, Query, Request, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use rusqlite::Connection;
use serde_json::{json, Map, Value};

use super::catalog::image;
use super::collection::blocking;
use super::game::GameParam;
use super::{ApiError, AppState};
use crate::collection::items::FieldErrors;
use crate::collection::query::like_contains;
use crate::domain::{Condition, Language};
use crate::scan::recognition::{match_outcome, same_name, Match, Reason};
use crate::scan::{self, Line, LineChanges, ScanError, Session};
use crate::vision::{recognize::recognize, store::load_current};

/// The largest photo of a capture.
pub const MAX_FRAME_BYTES: usize = 2 * 1024 * 1024;
/// What a capture request may carry: the photo plus the multipart framing, so a too big photo reaches the validator.
pub const CAPTURE_LIMIT: usize = MAX_FRAME_BYTES + 1024 * 1024;
const SEARCH_LIMIT: i64 = 20;
const SESSION_LIST_LIMIT: usize = 10;
const REQUIRED: &str = "This field is required.";
const NULL: &str = "This field may not be null.";

impl From<ScanError> for ApiError {
    fn from(e: ScanError) -> Self {
        match e {
            ScanError::AlreadySaved => ApiError::Closed,
            ScanError::NeedsConfirmation => {
                ApiError::Blocked("Some cards still need confirmation.".into())
            }
            ScanError::TooMany => {
                ApiError::Blocked("A saved stack would hold too many copies.".into())
            }
            ScanError::Db(e) => e.into(),
        }
    }
}

// ---- request fields (DRF's wording) ----

fn body_object(bytes: &Bytes) -> Result<Map<String, Value>, ApiError> {
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Ok(Map::new());
    }
    match serde_json::from_slice::<Value>(bytes).map_err(|_| ApiError::ParseError)? {
        Value::Object(map) => Ok(map),
        other => Err(not_a_dictionary(&other)),
    }
}

fn not_a_dictionary(value: &Value) -> ApiError {
    let kind = match value {
        Value::Array(_) => "list",
        Value::String(_) => "str",
        Value::Number(n) if n.is_f64() => "float",
        Value::Number(_) => "int",
        Value::Bool(_) => "bool",
        _ => "NoneType",
    };
    ApiError::Invalid(FieldErrors::from([(
        "non_field_errors".into(),
        vec![format!(
            "Invalid data. Expected a dictionary, but got {kind}."
        )],
    )]))
}

/// The fields of a request body being validated: every field is checked, the messages of all are reported.
struct Fields<'a> {
    body: &'a Map<String, Value>,
    errors: FieldErrors,
}

impl<'a> Fields<'a> {
    fn new(body: &'a Map<String, Value>) -> Self {
        Fields {
            body,
            errors: FieldErrors::new(),
        }
    }

    fn fail(&mut self, name: &str, message: impl Into<String>) {
        self.errors
            .entry(name.into())
            .or_default()
            .push(message.into());
    }

    /// The value sent for `name`; `None` when absent (a required one is reported) or null where null is allowed.
    fn value(&mut self, name: &str, required: bool, nullable: bool) -> Option<&'a Value> {
        match self.body.get(name) {
            None if required => {
                self.fail(name, REQUIRED);
                None
            }
            None => None,
            Some(Value::Null) if nullable => None,
            Some(Value::Null) => {
                self.fail(name, NULL);
                None
            }
            Some(v) => Some(v),
        }
    }

    fn choice<T>(
        &mut self,
        name: &str,
        required: bool,
        nullable: bool,
        parse: fn(&str) -> Option<T>,
    ) -> Option<T> {
        let v = self.value(name, required, nullable)?;
        let text = match v {
            Value::String(s) => s.to_uppercase(),
            other => other.to_string(),
        };
        let found = parse(&text);
        if found.is_none() {
            let shown = match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            self.fail(name, format!("\"{shown}\" is not a valid choice."));
        }
        found
    }

    fn boolean(&mut self, name: &str) -> Option<bool> {
        let v = self.value(name, false, false)?;
        let parsed = match v {
            Value::Bool(b) => Some(*b),
            Value::Number(n) => match n.as_i64() {
                Some(1) => Some(true),
                Some(0) => Some(false),
                _ => None,
            },
            Value::String(s) => match s.to_lowercase().as_str() {
                "t" | "true" | "y" | "yes" | "on" | "1" => Some(true),
                "f" | "false" | "n" | "no" | "off" | "0" => Some(false),
                _ => None,
            },
            _ => None,
        };
        if parsed.is_none() {
            self.fail(name, "Must be a valid boolean.");
        }
        parsed
    }

    fn quantity(&mut self, name: &str) -> Option<i64> {
        let v = self.value(name, false, false)?;
        let n = match v {
            Value::Number(n) => n.as_i64(),
            Value::String(s) => s.trim().parse().ok(),
            _ => None,
        };
        match n {
            None => {
                self.fail(name, "A valid integer is required.");
                None
            }
            Some(n) if n < 0 => {
                self.fail(name, "Ensure this value is greater than or equal to 0.");
                None
            }
            Some(n) if n > crate::collection::items::MAX_QUANTITY_VALUE => {
                self.fail(
                    name,
                    format!(
                        "Ensure this value is less than or equal to {}.",
                        crate::collection::items::MAX_QUANTITY_VALUE
                    ),
                );
                None
            }
            Some(n) => Some(n),
        }
    }

    /// A string of at most `max` characters, trimmed; `None` when absent, null or blank.
    fn text(&mut self, name: &str, required: bool, max: usize) -> Option<String> {
        let v = self.value(name, required, true)?;
        let Value::String(s) = v else {
            self.fail(name, "Not a valid string.");
            return None;
        };
        if s.chars().count() > max {
            self.fail(
                name,
                format!("Ensure this field has no more than {max} characters."),
            );
            return None;
        }
        let s = s.trim();
        (!s.is_empty()).then(|| s.to_owned())
    }

    /// The raw value of a relation field (a primary key), as the text DRF shows in its messages.
    fn key(&mut self, name: &str, required: bool, nullable: bool) -> Option<String> {
        match self.value(name, required, nullable)? {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) if n.is_i64() => Some(n.to_string()),
            other => {
                let kind = match other {
                    Value::Array(_) => "list",
                    Value::Object(_) => "dict",
                    Value::Bool(_) => "bool",
                    _ => "float",
                };
                self.fail(
                    name,
                    format!("Incorrect type. Expected pk value, received {kind}."),
                );
                None
            }
        }
    }

    fn finish(self) -> Result<(), ApiError> {
        if self.errors.is_empty() {
            Ok(())
        } else {
            Err(ApiError::Invalid(self.errors))
        }
    }
}

fn single_error(field: &str, message: String) -> ApiError {
    ApiError::Invalid(FieldErrors::from([(field.into(), vec![message])]))
}

/// The id of the lot of a code (blank or null: none); an unknown code is a validation error.
fn lot_of(conn: &Connection, code: Option<&str>) -> Result<Option<i64>, ApiError> {
    let Some(code) = code else {
        return Ok(None);
    };
    use rusqlite::OptionalExtension;
    conn.query_row(
        "SELECT id FROM purchase_lot WHERE code = ?1 COLLATE NOCASE",
        [code],
        |r| r.get(0),
    )
    .optional()?
    .map(Some)
    .ok_or_else(|| single_error("lot", format!("Unknown purchase lot '{code}'.")))
}

// ---- responses ----

fn expansion_json(e: &scan::Expansion) -> Value {
    json!({"id": e.id, "code": e.code, "name": e.name})
}

/// The printings of `ids` as the scan API shows them, by id.
fn printings(conn: &Connection, ids: &[String]) -> Result<HashMap<String, Value>, ApiError> {
    let mut out = HashMap::new();
    let unique: Vec<&String> = ids.iter().collect::<HashSet<_>>().into_iter().collect();
    for chunk in unique.chunks(500) {
        let marks = vec!["?"; chunk.len()].join(",");
        let mut stmt = conn.prepare(&format!(
            "SELECT p.id, p.kind, p.name, p.number, p.variant, p.rarity, p.image_url, p.image_large_url, \
             e.rowid, e.code, e.name FROM printing p JOIN expansion e ON e.code = p.expansion_code \
             WHERE p.id IN ({marks})"
        ))?;
        let rows = stmt.query_map(rusqlite::params_from_iter(chunk.iter()), |r| {
            let id: String = r.get(0)?;
            let (small, large): (String, String) = (r.get(6)?, r.get(7)?);
            let value = json!({
                "id": id,
                "kind": r.get::<_, String>(1)?,
                "name": r.get::<_, String>(2)?,
                "number": r.get::<_, String>(3)?,
                "variant": r.get::<_, String>(4)?,
                "rarity": r.get::<_, String>(5)?,
                "image_url": image(&id, &small, "normal"),
                "image_large_url": image(&id, &large, "large"),
                "expansion": {"id": r.get::<_, i64>(8)?, "code": r.get::<_, String>(9)?, "name": r.get::<_, String>(10)?},
            });
            Ok((id, value))
        })?;
        for row in rows {
            let (id, value) = row?;
            out.insert(id, value);
        }
    }
    Ok(out)
}

fn lines_json(conn: &Connection, lines: &[Line]) -> Result<Vec<Value>, ApiError> {
    let mut ids: Vec<String> = Vec::new();
    for line in lines {
        ids.extend(line.printing_id.clone());
        if line.needs_confirmation {
            ids.extend(line.candidates.iter().cloned());
        }
    }
    let known = printings(conn, &ids)?;
    Ok(lines
        .iter()
        .map(|line| {
            // ids the catalog dropped since the capture are left out
            let candidates: Vec<Value> = if line.needs_confirmation {
                line.candidates
                    .iter()
                    .filter_map(|id| known.get(id))
                    .map(|p| {
                        let mut p = p.clone();
                        p["matches_name"] = json!(
                            !line.read_name.is_empty()
                                && same_name(p["name"].as_str().unwrap_or(""), &line.read_name)
                        );
                        p
                    })
                    .collect()
            } else {
                Vec::new()
            };
            json!({
                "uuid": line.uuid,
                "printing": line.printing_id.as_ref().and_then(|id| known.get(id)),
                "language": line.language,
                "foil": line.foil,
                "condition": line.condition,
                "quantity": line.quantity,
                "needs_confirmation": line.needs_confirmation,
                "read_name": line.read_name,
                "frame_url": line.has_frame.then(|| format!("/api/scan/lines/{}/frame.jpg", line.uuid)),
                "candidates": candidates,
            })
        })
        .collect())
}

fn line_json(conn: &Connection, line: &Line) -> Result<Value, ApiError> {
    Ok(lines_json(conn, std::slice::from_ref(line))?.remove(0))
}

fn session_json(conn: &Connection, s: &Session) -> Result<Value, ApiError> {
    let last = match scan::last_line(conn, s.id)? {
        Some(line) => line_json(conn, &line)?,
        None => Value::Null,
    };
    Ok(json!({
        "uuid": s.uuid,
        "status": if s.saved { "saved" } else { "open" },
        "game": "mtg",
        "expansion": s.expansion.as_ref().map(expansion_json),
        "default_condition": s.condition,
        "default_language": s.language,
        "count": scan::copies(conn, s.id)?,
        "last_line": last,
        "lot": s.lot,
    }))
}

fn line_result(conn: &Connection, line: Option<&Line>, session_id: i64) -> Result<Value, ApiError> {
    let line = match line {
        Some(line) => line_json(conn, line)?,
        None => Value::Null,
    };
    Ok(json!({"line": line, "count": scan::copies(conn, session_id)?}))
}

fn choices<T: Copy>(
    all: &[T],
    code: fn(T) -> &'static str,
    label: fn(T) -> &'static str,
) -> Vec<Value> {
    all.iter()
        .map(|c| json!({"code": code(*c), "label": label(*c)}))
        .collect()
}

// ---- lookups ----

fn get_session(conn: &Connection, uuid: &str, open_only: bool) -> Result<Session, ApiError> {
    let session = scan::session(conn, uuid)?.ok_or(ApiError::NotFound)?;
    if open_only && session.saved {
        return Err(ApiError::Closed);
    }
    Ok(session)
}

/// An open session's line: the session of a line that is saved answers 409.
fn get_line(conn: &Connection, uuid: &str) -> Result<(Line, Session), ApiError> {
    let line = scan::line(conn, uuid)?.ok_or(ApiError::NotFound)?;
    let session = scan::session_by_id(conn, line.session_id)?.ok_or(ApiError::NotFound)?;
    if session.saved {
        return Err(ApiError::Closed);
    }
    Ok((line, session))
}

fn catalog_is_empty(conn: &Connection) -> Result<bool, ApiError> {
    let any: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM expansion)", [], |r| r.get(0))?;
    Ok(!any)
}

const CATALOG_EMPTY: &str = "The card catalog is empty: update the catalog first.";
const NO_RECOGNITION: &str = "Card recognition is not available until the catalog update builds it: run \"Update catalog\". You can still add cards by name.";

// ---- setup and sessions ----

/// `GET /api/scan/setup/`.
pub async fn setup(_: GameParam, State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    // reading the index may take a while after a rebuild: not while holding the database
    let data_dir = state.data_dir.clone();
    let recognition = tokio::task::spawn_blocking(move || load_current(&data_dir).is_some())
        .await
        .map_err(|e| ApiError::Internal(e.to_string()))?;
    let body = blocking(&state, move |conn| {
        let mut stmt = conn.prepare("SELECT rowid, code, name FROM expansion ORDER BY name, code")?;
        let expansions: Vec<Value> = stmt
            .query_map([], |r| {
                Ok(json!({"id": r.get::<_, i64>(0)?, "code": r.get::<_, String>(1)?, "name": r.get::<_, String>(2)?}))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let last = scan::last_session(conn)?;
        let defaults = match &last {
            Some(s) => json!({
                "expansion_id": s.expansion.as_ref().map(|e| e.id),
                "condition": s.condition,
                "language": s.language,
            }),
            None => json!({"expansion_id": null, "condition": "NM", "language": "EN"}),
        };
        let missing = if catalog_is_empty(conn)? {
            vec![json!({"message": CATALOG_EMPTY, "url": ""})]
        } else if !recognition {
            vec![json!({"message": NO_RECOGNITION, "url": ""})]
        } else {
            vec![]
        };
        Ok(json!({
            "expansions": expansions,
            "conditions": choices(Condition::ALL, Condition::code, Condition::label),
            "languages": choices(Language::ALL, Language::code, Language::label),
            "defaults": defaults,
            "missing": missing,
            "warnings": [],
        }))
    })
    .await?;
    Ok(Json(body))
}

/// `?game=` of a listing: absent or blank is every game, anything but Magic is unknown.
fn game_filter(params: &HashMap<String, String>) -> Result<(), ApiError> {
    match params.get("game").map(|g| g.trim()) {
        None | Some("") | Some("mtg") => Ok(()),
        Some(_) => Err(ApiError::NotFound),
    }
}

/// `GET /api/scan/sessions/`: the open sessions, most recent activity first.
pub async fn sessions(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    game_filter(&params)?;
    let body = blocking(&state, |conn| {
        let mut results = Vec::new();
        for (session, activity) in scan::open_sessions(conn, SESSION_LIST_LIMIT)? {
            let mut item = session_json(conn, &session)?;
            item["created_at"] = json!(session.created_at);
            item["updated_at"] = json!(activity);
            results.push(item);
        }
        Ok(json!({"results": results}))
    })
    .await?;
    Ok(Json(body))
}

/// `POST /api/scan/sessions/`.
pub async fn start(State(state): State<AppState>, bytes: Bytes) -> Result<Response, ApiError> {
    let body = body_object(&bytes)?;
    let body = blocking(&state, move |conn| {
        let mut f = Fields::new(&body);
        match f.value("game", false, true) {
            Some(Value::String(slug)) if slug == "mtg" => {}
            Some(other) => {
                let slug = other
                    .as_str()
                    .map_or_else(|| other.to_string(), str::to_owned);
                f.fail("game", format!("Unknown game '{slug}'."));
            }
            None => {}
        }
        let expansion_key = f.key("expansion_id", false, true);
        let condition = f
            .choice("condition", false, false, Condition::from_code)
            .unwrap_or(Condition::NearMint);
        let language = f
            .choice("language", false, false, Language::from_code)
            .unwrap_or(Language::En);
        let lot = f.text("lot", false, 20);
        let mut errors = std::mem::take(&mut f.errors);
        let expansion = match expansion_key {
            Some(key) => {
                use rusqlite::OptionalExtension;
                let found: Option<String> = match key.parse::<i64>() {
                    Ok(id) => conn
                        .query_row("SELECT code FROM expansion WHERE rowid = ?1", [id], |r| {
                            r.get(0)
                        })
                        .optional()?,
                    Err(_) => None,
                };
                if found.is_none() {
                    errors
                        .entry("expansion_id".into())
                        .or_default()
                        .push(format!("Invalid pk \"{key}\" - object does not exist."));
                }
                found
            }
            None => None,
        };
        let lot = if errors.contains_key("lot") {
            None
        } else {
            match lot_of(conn, lot.as_deref()) {
                Ok(lot) => lot,
                Err(ApiError::Invalid(e)) => {
                    errors.extend(e);
                    None
                }
                Err(e) => return Err(e),
            }
        };
        if !errors.is_empty() {
            return Err(ApiError::Invalid(errors));
        }
        let uuid = scan::start_session(conn, expansion.as_deref(), condition, language, lot)?;
        let session = get_session(conn, &uuid, false)?;
        Ok(json!({"session": session_json(conn, &session)?, "warnings": []}))
    })
    .await?;
    Ok((StatusCode::CREATED, Json(body)).into_response())
}

/// `GET/PATCH/DELETE /api/scan/sessions/{uuid}/`.
pub async fn session_detail(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
    method: axum::http::Method,
    bytes: Bytes,
) -> Result<Response, ApiError> {
    use axum::http::Method;
    if method == Method::PATCH {
        let body = body_object(&bytes)?;
        let out = blocking(&state, move |conn| {
            let session = get_session(conn, &uuid, true)?;
            let mut f = Fields::new(&body);
            let code = f.text("lot", true, 20);
            f.finish()?;
            let lot = lot_of(conn, code.as_deref())?;
            conn.execute(
                "UPDATE scan_session SET lot_id = ?2, updated_at = ?3 WHERE id = ?1",
                rusqlite::params![session.id, lot, crate::collection::timestamp()],
            )?;
            let session = get_session(conn, &uuid, true)?;
            Ok(json!({"session": session_json(conn, &session)?}))
        })
        .await?;
        return Ok(Json(out).into_response());
    }
    if method == Method::DELETE {
        blocking(&state, move |conn| {
            get_session(conn, &uuid, true)?;
            if !scan::discard_session(conn, &uuid)? {
                return Err(ApiError::NotFound);
            }
            Ok(())
        })
        .await?;
        return Ok(StatusCode::NO_CONTENT.into_response());
    }
    let out = blocking(&state, move |conn| {
        let session = get_session(conn, &uuid, false)?;
        Ok(json!({"session": session_json(conn, &session)?}))
    })
    .await?;
    Ok(Json(out).into_response())
}

// ---- captures ----

fn frame_error(message: &str) -> ApiError {
    single_error("frame", message.into())
}

fn capture_body(
    result: &str,
    message: &str,
    line: Value,
    count: i64,
    status: StatusCode,
) -> Response {
    (
        status,
        Json(json!({"result": result, "message": message, "line": line, "count": count})),
    )
        .into_response()
}

/// The answer for a line a capture ended in: added (certain) or confirm (to pick among the candidates).
fn line_answer(conn: &Connection, line: &Line, session_id: i64) -> Result<Response, ApiError> {
    let count = scan::copies(conn, session_id)?;
    let json = line_json(conn, line)?;
    if line.needs_confirmation {
        return Ok(capture_body(
            "confirm",
            "Which one is it?",
            json,
            count,
            StatusCode::OK,
        ));
    }
    let copies = if line.quantity == 1 { "copy" } else { "copies" };
    Ok(capture_body(
        "added",
        &format!("Added · {} {copies}", line.quantity),
        json,
        count,
        StatusCode::OK,
    ))
}

/// `POST /api/scan/sessions/{uuid}/captures/`: the multipart fields `frame` (the photo) and `capture_id`.
pub async fn captures(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
    req: Request,
) -> Result<Response, ApiError> {
    let session = {
        let uuid = uuid.clone();
        blocking(&state, move |conn| get_session(conn, &uuid, true)).await?
    };
    let content_type = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    if !content_type.starts_with("multipart/form-data") {
        let kind = content_type
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_owned();
        return Err(ApiError::UnsupportedMediaType(kind));
    }
    let mut multipart = Multipart::from_request(req, &())
        .await
        .map_err(|_| frame_error("No file was submitted."))?;
    let unreadable = |e: axum::extract::multipart::MultipartError| {
        if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
            frame_error("The photo is too large — try again.")
        } else {
            frame_error("The upload could not be read.")
        }
    };
    let mut frame: Option<Bytes> = None;
    let mut capture_id = String::new();
    let mut not_a_file = false;
    while let Some(field) = multipart.next_field().await.map_err(unreadable)? {
        match field.name() {
            Some("frame") if field.file_name().is_some() => {
                frame = Some(field.bytes().await.map_err(unreadable)?);
            }
            Some("frame") => not_a_file = true,
            Some("capture_id") => capture_id = field.text().await.map_err(unreadable)?,
            _ => {}
        }
    }
    let mut errors = FieldErrors::new();
    match &frame {
        None if not_a_file => errors.insert(
            "frame".into(),
            vec!["The submitted data was not a file. Check the encoding type on the form.".into()],
        ),
        None => errors.insert("frame".into(), vec!["No file was submitted.".into()]),
        Some(f) if f.is_empty() => {
            errors.insert("frame".into(), vec!["The submitted file is empty.".into()])
        }
        Some(f) if f.len() > MAX_FRAME_BYTES => errors.insert(
            "frame".into(),
            vec!["The photo is too large — try again.".into()],
        ),
        Some(_) => None,
    };
    if capture_id.chars().count() > 64 {
        errors.insert(
            "capture_id".into(),
            vec!["Ensure this field has no more than 64 characters.".into()],
        );
    }
    if !errors.is_empty() {
        return Err(ApiError::Invalid(errors));
    }
    let frame = frame.expect("validated").to_vec();

    let empty = blocking(&state, |conn| catalog_is_empty(conn)).await?;
    if empty {
        return Err(ApiError::ServiceMissing(CATALOG_EMPTY.into()));
    }
    let data_dir = state.data_dir.clone();
    let index = tokio::task::spawn_blocking(move || load_current(&data_dir))
        .await
        .map_err(|e| ApiError::Internal(e.to_string()))?
        .ok_or_else(|| ApiError::ServiceMissing(NO_RECOGNITION.into()))?;

    // detached: a client that gives up must not leave the capture reserved for ever
    tokio::spawn(process(state, session, capture_id, frame, index))
        .await
        .map_err(|e| ApiError::Internal(e.to_string()))?
}

async fn process(
    state: AppState,
    session: Session,
    capture_id: String,
    frame: Vec<u8>,
    index: std::sync::Arc<crate::vision::index::Index>,
) -> Result<Response, ApiError> {
    let capture = if capture_id.is_empty() {
        None
    } else {
        let (session_id, id) = (session.id, capture_id.clone());
        let reserved = blocking(&state, move |conn| {
            Ok(scan::reserve_capture(conn, session_id, &id)?)
        })
        .await?;
        match reserved {
            scan::Reservation::Created(capture) => Some(capture),
            scan::Reservation::Seen { done: false, .. } => {
                let count =
                    blocking(&state, move |conn| Ok(scan::copies(conn, session_id)?)).await?;
                return Ok(capture_body(
                    "busy",
                    "Still recognising the previous photo…",
                    Value::Null,
                    count,
                    StatusCode::ACCEPTED,
                ));
            }
            scan::Reservation::Seen { line, .. } => {
                return blocking(&state, move |conn| {
                    match line
                        .map(|id| scan::line_by_id(conn, id))
                        .transpose()?
                        .flatten()
                    {
                        // recognised, then undone or removed
                        None => Ok(capture_body(
                            "handled",
                            "Already handled",
                            Value::Null,
                            scan::copies(conn, session_id)?,
                            StatusCode::OK,
                        )),
                        Some(line) => line_answer(conn, &line, session_id),
                    }
                })
                .await;
            }
        }
    };
    let outcome = recognise(&state, &session, frame.clone(), index, capture).await;
    if outcome.is_err() {
        if let Some(capture) = capture {
            let _ = blocking(&state, move |conn| {
                Ok(scan::release_capture(conn, capture)?)
            })
            .await;
        }
    }
    outcome
}

async fn recognise(
    state: &AppState,
    session: &Session,
    frame: Vec<u8>,
    index: std::sync::Arc<crate::vision::index::Index>,
    capture: Option<i64>,
) -> Result<Response, ApiError> {
    let lock = session.expansion.as_ref().map(|e| e.code.clone());
    let photo = frame.clone();
    // CPU heavy: on a blocking thread, with no lock on the database
    let outcome = tokio::task::spawn_blocking(move || recognize(&photo, &index, lock.as_deref()))
        .await
        .map_err(|e| ApiError::Internal(e.to_string()))?;
    let session = session.clone();
    blocking(state, move |conn| {
        let found: Match = match_outcome(conn, outcome)?;
        if found.reason == Reason::NoCard {
            // an empty table, a hand, a blurred frame: nothing is kept, the camera can retry
            if let Some(capture) = capture {
                scan::release_capture(conn, capture)?;
            }
            return Ok(capture_body(
                "no_card",
                "No card in the picture — frame a card",
                Value::Null,
                scan::copies(conn, session.id)?,
                StatusCode::OK,
            ));
        }
        let id = scan::add_capture(conn, &session, &found, &frame, capture)?;
        let line = scan::line_by_id(conn, id)?.ok_or(ApiError::NotFound)?;
        line_answer(conn, &line, session.id)
    })
    .await
}

// ---- search, manual, review, save ----

/// `GET /api/scan/sessions/{uuid}/search/?q=&set=`.
pub async fn search(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    let body = blocking(&state, move |conn| {
        let session = get_session(conn, &uuid, false)?;
        let asked = params.get("set").map(|s| s.trim().to_lowercase()).unwrap_or_default();
        let place: Option<String> = if asked == "all" {
            None
        } else {
            use rusqlite::OptionalExtension;
            let found: Option<String> = if asked.is_empty() {
                None
            } else {
                conn.query_row("SELECT code FROM expansion WHERE code = ?1", [&asked], |r| r.get(0))
                    .optional()?
            };
            found.or_else(|| session.expansion.as_ref().map(|e| e.code.clone()))
        };
        let q = params.get("q").map(|q| q.trim()).unwrap_or("");
        let ids: Vec<String> = if q.is_empty() {
            Vec::new()
        } else {
            let mut stmt = conn.prepare(
                "SELECT id FROM printing WHERE (?1 IS NULL OR expansion_code = ?1) AND name LIKE ?2 ESCAPE '\\' \
                 ORDER BY name, id LIMIT ?3",
            )?;
            let rows = stmt.query_map(
                rusqlite::params![place, like_contains(q), SEARCH_LIMIT],
                |r| r.get(0),
            )?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let found = printings(conn, &ids)?;
        let results: Vec<&Value> = ids.iter().filter_map(|id| found.get(id)).collect();
        Ok(json!({"results": results, "where": place, "warnings": []}))
    })
    .await?;
    Ok(Json(body))
}

/// The printing, language and finish of a pick (`printing_id`, `language`, `foil`), plus `condition` when asked.
struct Pick {
    printing: String,
    language: Language,
    foil: bool,
    condition: Option<Condition>,
}

fn pick(
    conn: &Connection,
    body: &Map<String, Value>,
    with_condition: bool,
) -> Result<Pick, ApiError> {
    let mut f = Fields::new(body);
    let key = f.key("printing_id", true, false);
    let language = f.choice("language", true, false, Language::from_code);
    let foil = f.boolean("foil").unwrap_or(false);
    let condition = if with_condition {
        f.choice("condition", false, true, Condition::from_code)
    } else {
        None
    };
    let mut errors = std::mem::take(&mut f.errors);
    let mut printing = None;
    if let Some(key) = key {
        let exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM printing WHERE id = ?1)",
            [&key],
            |r| r.get(0),
        )?;
        if exists {
            printing = Some(key);
        } else {
            errors
                .entry("printing_id".into())
                .or_default()
                .push(format!("Invalid pk \"{key}\" - object does not exist."));
        }
    }
    match (errors.is_empty(), printing, language) {
        (true, Some(printing), Some(language)) => Ok(Pick {
            printing,
            language,
            foil,
            condition,
        }),
        _ => Err(ApiError::Invalid(errors)),
    }
}

/// `POST /api/scan/sessions/{uuid}/manual/`: one copy of a card picked by hand.
pub async fn manual(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
    bytes: Bytes,
) -> Result<Json<Value>, ApiError> {
    let body = body_object(&bytes)?;
    let out = blocking(&state, move |conn| {
        let session = get_session(conn, &uuid, true)?;
        let p = pick(conn, &body, false)?;
        let id = scan::add_manual(conn, &session, &p.printing, p.language, p.foil)?;
        let line = scan::line_by_id(conn, id)?;
        line_result(conn, line.as_ref(), session.id)
    })
    .await?;
    Ok(Json(out))
}

/// `GET /api/scan/sessions/{uuid}/review/`.
pub async fn review(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let out = blocking(&state, move |conn| {
        let session = get_session(conn, &uuid, false)?;
        let all = scan::lines(conn, session.id)?;
        let json = lines_json(conn, &all)?;
        let (mut confirmed, mut pending) = (Vec::new(), Vec::new());
        for (line, json) in all.iter().zip(json) {
            if line.needs_confirmation {
                pending.push(json);
            } else {
                confirmed.push(json);
            }
        }
        Ok(json!({
            "session": session_json(conn, &session)?,
            "unique": confirmed.len(),
            "lines": confirmed,
            "pending": pending,
            "copies": all.iter().map(|l| l.quantity).sum::<i64>(),
        }))
    })
    .await?;
    Ok(Json(out))
}

/// `POST /api/scan/sessions/{uuid}/save/`: the cards go into the collection.
pub async fn save(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let out = blocking(&state, move |conn| {
        get_session(conn, &uuid, true)?;
        let saved = scan::save_session(conn, &uuid)?.ok_or(ApiError::NotFound)?;
        Ok(json!({
            "saved": saved,
            "redirect": "/mtg/inventory",
            "messages": [{"level": "success", "text": format!("Saved {saved} cards.")}],
        }))
    })
    .await?;
    Ok(Json(out))
}

// ---- lines ----

/// `PATCH /api/scan/lines/{uuid}/`: foil, condition, language, quantity (0 removes the line).
pub async fn line_detail(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
    bytes: Bytes,
) -> Result<Json<Value>, ApiError> {
    let body = body_object_or_value(&bytes)?;
    let out = blocking(&state, move |conn| {
        let (line, session) = get_line(conn, &uuid)?;
        let map = match &body {
            Value::Object(map) => map,
            other => return Err(not_a_dictionary(other)),
        };
        let mut f = Fields::new(map);
        let changes = LineChanges {
            foil: f.boolean("foil"),
            condition: f.choice("condition", false, false, Condition::from_code),
            language: f.choice("language", false, false, Language::from_code),
            quantity: f.quantity("quantity"),
        };
        if f.errors.is_empty() {
            let mut unknown: Vec<&String> = map
                .keys()
                .filter(|k| !["foil", "condition", "language", "quantity"].contains(&k.as_str()))
                .collect();
            unknown.sort();
            for name in unknown {
                f.fail(name, "Unknown field.");
            }
        }
        if f.errors.is_empty() && map.is_empty() {
            f.fail("non_field_errors", "Nothing to change.");
        }
        f.finish()?;
        let survivor = scan::update_line(conn, line, changes)?;
        let line = survivor
            .map(|id| scan::line_by_id(conn, id))
            .transpose()?
            .flatten();
        line_result(conn, line.as_ref(), session.id)
    })
    .await?;
    Ok(Json(out))
}

/// Like `body_object`, but keeps a body that is not an object so the caller words the error.
fn body_object_or_value(bytes: &Bytes) -> Result<Value, ApiError> {
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Ok(json!({}));
    }
    serde_json::from_slice(bytes).map_err(|_| ApiError::ParseError)
}

/// `POST /api/scan/lines/{uuid}/undo/`: takes back the last copy of a line.
pub async fn line_undo(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let out = blocking(&state, move |conn| {
        let (line, session) = get_line(conn, &uuid)?;
        let survivor = scan::undo(conn, &line)?;
        let line = survivor
            .map(|id| scan::line_by_id(conn, id))
            .transpose()?
            .flatten();
        line_result(conn, line.as_ref(), session.id)
    })
    .await?;
    Ok(Json(out))
}

/// `POST /api/scan/lines/{uuid}/confirm/`: which card a line is; a line already confirmed is returned unchanged.
pub async fn line_confirm(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
    bytes: Bytes,
) -> Result<Json<Value>, ApiError> {
    let body = body_object(&bytes);
    let out = blocking(&state, move |conn| {
        let (line, session) = get_line(conn, &uuid)?;
        if !line.needs_confirmation {
            return line_result(conn, Some(&line), session.id);
        }
        let p = pick(conn, &body?, true)?;
        let condition = p
            .condition
            .map_or_else(|| session.condition.clone(), |c| c.code().to_owned());
        let id = scan::confirm_line(conn, line, &p.printing, p.language, p.foil, &condition)?;
        let line = scan::line_by_id(conn, id)?;
        line_result(conn, line.as_ref(), session.id)
    })
    .await?;
    Ok(Json(out))
}

/// `GET /api/scan/lines/{uuid}/frame.jpg`: the photo of a line that needs confirmation.
pub async fn line_frame(
    State(state): State<AppState>,
    Path(uuid): Path<String>,
) -> Result<Response, ApiError> {
    let frame = blocking(&state, move |conn| Ok(scan::frame(conn, &uuid)?)).await?;
    let bytes = frame.ok_or(ApiError::NotFound)?;
    Ok(([(header::CONTENT_TYPE, "image/jpeg")], bytes).into_response())
}
