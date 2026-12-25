//! Camera scan sessions: the draft list of scanned cards and saving it into the collection (`ledger/scan.py`).

pub mod recognition;

use rand::RngCore;
use rusqlite::{params, Connection, OptionalExtension};

use crate::collection::items::{self, ItemError};
use crate::collection::timestamp;
use crate::domain::{Condition, Language, ScanStatus};
use crate::sync::{self, Level};
use recognition::Match;

#[derive(Debug)]
pub enum ScanError {
    /// 409 `closed`: the session was already saved.
    AlreadySaved,
    /// Some lines still wait for the owner to pick the card.
    NeedsConfirmation,
    /// A saved stack would get more copies than it can hold.
    TooMany,
    Db(rusqlite::Error),
}

impl From<rusqlite::Error> for ScanError {
    fn from(e: rusqlite::Error) -> Self {
        ScanError::Db(e)
    }
}

impl From<crate::Error> for ScanError {
    fn from(e: crate::Error) -> Self {
        match e {
            crate::Error::Db(e) => ScanError::Db(e),
            e => ScanError::Db(rusqlite::Error::ToSqlConversionFailure(Box::new(e))),
        }
    }
}

type Result<T> = std::result::Result<T, ScanError>;

/// A random version 4 UUID in its hyphenated form, as Django writes it.
pub fn uuid4() -> String {
    let mut b = [0u8; 16];
    rand::rng().fill_bytes(&mut b);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expansion {
    /// The row id of the expansion table (the API's integer id).
    pub id: i64,
    pub code: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct Session {
    pub id: i64,
    pub uuid: String,
    pub expansion: Option<Expansion>,
    pub condition: String,
    pub language: String,
    pub lot_id: Option<i64>,
    pub lot: Option<String>,
    pub saved: bool,
    pub created_at: String,
    pub updated_at: String,
}

const SESSION_COLUMNS: &str =
    "s.id, s.uuid, e.rowid, e.code, e.name, s.default_condition, s.default_language, \
     s.lot_id, l.code, s.status, s.created_at, s.updated_at";
const SESSION_FROM: &str =
    "scan_session s LEFT JOIN expansion e ON e.code = s.expansion_id LEFT JOIN purchase_lot l ON l.id = s.lot_id";

fn session_row(r: &rusqlite::Row) -> rusqlite::Result<Session> {
    let expansion = match r.get::<_, Option<i64>>(2)? {
        Some(id) => Some(Expansion {
            id,
            code: r.get(3)?,
            name: r.get(4)?,
        }),
        None => None,
    };
    Ok(Session {
        id: r.get(0)?,
        uuid: r.get(1)?,
        expansion,
        condition: r.get(5)?,
        language: r.get(6)?,
        lot_id: r.get(7)?,
        lot: r.get(8)?,
        saved: r.get::<_, String>(9)? == ScanStatus::Saved.code(),
        created_at: r.get(10)?,
        updated_at: r.get(11)?,
    })
}

pub fn session(conn: &Connection, uuid: &str) -> Result<Option<Session>> {
    Ok(conn
        .query_row(
            &format!("SELECT {SESSION_COLUMNS} FROM {SESSION_FROM} WHERE s.uuid = ?1"),
            [uuid],
            session_row,
        )
        .optional()?)
}

/// New session (expansion: a code or None for every one; lot: the purchase lot the saved items get). Returns its uuid.
pub fn start_session(
    conn: &Connection,
    expansion: Option<&str>,
    condition: Condition,
    language: Language,
    lot: Option<i64>,
) -> Result<String> {
    let (uuid, now) = (uuid4(), timestamp());
    conn.execute(
        "INSERT INTO scan_session(uuid, expansion_id, default_condition, default_language, lot_id, created_at, \
         updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
        params![uuid, expansion, condition.code(), language.code(), lot, now],
    )?;
    Ok(uuid)
}

pub fn session_by_id(conn: &Connection, id: i64) -> Result<Option<Session>> {
    Ok(conn
        .query_row(
            &format!("SELECT {SESSION_COLUMNS} FROM {SESSION_FROM} WHERE s.id = ?1"),
            [id],
            session_row,
        )
        .optional()?)
}

/// The most recently created session: the defaults of the next one.
pub fn last_session(conn: &Connection) -> Result<Option<Session>> {
    Ok(conn
        .query_row(
            &format!("SELECT {SESSION_COLUMNS} FROM {SESSION_FROM} ORDER BY s.created_at DESC, s.id DESC LIMIT 1"),
            [],
            session_row,
        )
        .optional()?)
}

/// The open sessions, most recent activity first, each with its last activity.
///
/// Adding or changing a card touches only its line, so the activity is the latest of the session's and its lines'.
pub fn open_sessions(conn: &Connection, limit: usize) -> Result<Vec<(Session, String)>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {SESSION_COLUMNS}, MAX(s.updated_at, COALESCE((SELECT MAX(x.updated_at) FROM scan_line x \
         WHERE x.session_id = s.id), s.updated_at)) AS activity \
         FROM {SESSION_FROM} WHERE s.status = 'open' ORDER BY activity DESC, s.id DESC LIMIT ?1"
    ))?;
    let rows = stmt.query_map([limit as i64], |r| {
        Ok((session_row(r)?, r.get::<_, String>(12)?))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[derive(Debug, Clone)]
pub struct Line {
    pub id: i64,
    pub uuid: String,
    pub session_id: i64,
    pub printing_id: Option<String>,
    pub language: String,
    pub foil: bool,
    pub condition: String,
    pub quantity: i64,
    pub needs_confirmation: bool,
    pub candidates: Vec<String>,
    pub read_name: String,
    pub has_frame: bool,
}

const LINE_COLUMNS: &str =
    "id, uuid, session_id, printing_id, language, foil, condition, quantity, \
     needs_confirmation, candidates, read_name, frame IS NOT NULL";

fn line_row(r: &rusqlite::Row) -> rusqlite::Result<Line> {
    let candidates: String = r.get(9)?;
    Ok(Line {
        id: r.get(0)?,
        uuid: r.get(1)?,
        session_id: r.get(2)?,
        printing_id: r.get(3)?,
        language: r.get(4)?,
        foil: r.get(5)?,
        condition: r.get(6)?,
        quantity: r.get(7)?,
        needs_confirmation: r.get(8)?,
        candidates: serde_json::from_str(&candidates).unwrap_or_default(),
        read_name: r.get(10)?,
        has_frame: r.get(11)?,
    })
}

pub fn line_by_id(conn: &Connection, id: i64) -> Result<Option<Line>> {
    Ok(conn
        .query_row(
            &format!("SELECT {LINE_COLUMNS} FROM scan_line WHERE id = ?1"),
            [id],
            line_row,
        )
        .optional()?)
}

pub fn line(conn: &Connection, uuid: &str) -> Result<Option<Line>> {
    Ok(conn
        .query_row(
            &format!("SELECT {LINE_COLUMNS} FROM scan_line WHERE uuid = ?1"),
            [uuid],
            line_row,
        )
        .optional()?)
}

/// The session's lines, in the order of the review: the confirmed ones first, newest scanned first.
pub fn lines(conn: &Connection, session_id: i64) -> Result<Vec<Line>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {LINE_COLUMNS} FROM scan_line WHERE session_id = ?1 \
         ORDER BY needs_confirmation, created_at DESC, id DESC"
    ))?;
    let rows = stmt.query_map([session_id], line_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The card added or changed last (confirmed lines only).
pub fn last_line(conn: &Connection, session_id: i64) -> Result<Option<Line>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {LINE_COLUMNS} FROM scan_line WHERE session_id = ?1 AND needs_confirmation = 0 \
                 ORDER BY updated_at DESC, id DESC LIMIT 1"
            ),
            [session_id],
            line_row,
        )
        .optional()?)
}

/// Cards in the session, counting every copy.
pub fn copies(conn: &Connection, session_id: i64) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COALESCE(SUM(quantity), 0) FROM scan_line WHERE session_id = ?1",
        [session_id],
        |r| r.get(0),
    )?)
}

/// The photo kept for a line that needs confirmation.
pub fn frame(conn: &Connection, uuid: &str) -> Result<Option<Vec<u8>>> {
    Ok(conn
        .query_row("SELECT frame FROM scan_line WHERE uuid = ?1", [uuid], |r| {
            r.get::<_, Option<Vec<u8>>>(0)
        })
        .optional()?
        .flatten())
}

/// Another confirmed line of the session with the same printing/language/foil/condition.
fn twin(conn: &Connection, session_id: i64, key: &LineKey, except: i64) -> Result<Option<i64>> {
    Ok(conn
        .query_row(
            "SELECT id FROM scan_line WHERE session_id = ?1 AND needs_confirmation = 0 AND printing_id IS ?2 \
             AND language = ?3 AND foil = ?4 AND condition = ?5 AND id != ?6 ORDER BY id LIMIT 1",
            params![session_id, key.printing, key.language, key.foil, key.condition, except],
            |r| r.get(0),
        )
        .optional()?)
}

struct LineKey {
    printing: Option<String>,
    language: String,
    foil: bool,
    condition: String,
}

/// Writes a confirmed line's new identity: folded into its twin if there is one. Returns the surviving line.
fn merge_or_save(conn: &Connection, line: &Line) -> Result<i64> {
    let key = LineKey {
        printing: line.printing_id.clone(),
        language: line.language.clone(),
        foil: line.foil,
        condition: line.condition.clone(),
    };
    let now = timestamp();
    let twin = if line.needs_confirmation {
        None
    } else {
        twin(conn, line.session_id, &key, line.id)?
    };
    match twin {
        None => {
            conn.execute(
                "UPDATE scan_line SET printing_id = ?2, language = ?3, foil = ?4, condition = ?5, quantity = ?6, \
                 needs_confirmation = ?7, updated_at = ?8 WHERE id = ?1",
                params![
                    line.id,
                    key.printing,
                    key.language,
                    key.foil,
                    key.condition,
                    line.quantity,
                    line.needs_confirmation,
                    now
                ],
            )?;
            Ok(line.id)
        }
        Some(twin) => {
            conn.execute(
                "UPDATE scan_line SET quantity = quantity + ?2, updated_at = ?3 WHERE id = ?1",
                params![twin, line.quantity, now],
            )?;
            conn.execute(
                "UPDATE scan_capture SET line_id = ?1 WHERE line_id = ?2",
                [twin, line.id],
            )?;
            conn.execute("DELETE FROM scan_line WHERE id = ?1", [line.id])?;
            Ok(twin)
        }
    }
}

/// One more copy of a card known for sure: added to the identical confirmed line, or a new one. Returns the line and
/// whether it was merged.
fn add_certain(
    conn: &Connection,
    session: &Session,
    printing: &str,
    language: &str,
    foil: bool,
) -> Result<(i64, bool)> {
    let key = LineKey {
        printing: Some(printing.to_owned()),
        language: language.to_owned(),
        foil,
        condition: session.condition.clone(),
    };
    let now = timestamp();
    if let Some(twin) = twin(conn, session.id, &key, -1)? {
        conn.execute(
            "UPDATE scan_line SET quantity = quantity + 1, updated_at = ?2 WHERE id = ?1",
            params![twin, now],
        )?;
        return Ok((twin, true));
    }
    conn.execute(
        "INSERT INTO scan_line(uuid, session_id, printing_id, language, foil, condition, created_at, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
        params![uuid4(), session.id, printing, language, foil, session.condition, now],
    )?;
    Ok((conn.last_insert_rowid(), false))
}

/// What `reserve_capture` found.
#[derive(Debug, PartialEq, Eq)]
pub enum Reservation {
    /// The capture id is ours now.
    Created(i64),
    /// Seen before: `done` once its first photo was recognised; `line` its line, `None` when since undone.
    Seen { done: bool, line: Option<i64> },
}

/// Claims a capture id, atomically: of two uploads with the same id only one gets `Created`.
pub fn reserve_capture(
    conn: &Connection,
    session_id: i64,
    capture_id: &str,
) -> Result<Reservation> {
    let made = conn.execute(
        "INSERT INTO scan_capture(session_id, capture_id, created_at) VALUES (?1, ?2, ?3) \
         ON CONFLICT(session_id, capture_id) DO NOTHING",
        params![session_id, capture_id, timestamp()],
    )?;
    if made == 1 {
        return Ok(Reservation::Created(conn.last_insert_rowid()));
    }
    let (done, line) = conn.query_row(
        "SELECT done, line_id FROM scan_capture WHERE session_id = ?1 AND capture_id = ?2",
        params![session_id, capture_id],
        |r| Ok((r.get::<_, bool>(0)?, r.get::<_, Option<i64>>(1)?)),
    )?;
    Ok(Reservation::Seen { done, line })
}

/// Forgets a capture that failed, so the camera can retry it with the same id.
pub fn release_capture(conn: &Connection, capture: i64) -> Result<()> {
    conn.execute(
        "DELETE FROM scan_capture WHERE id = ?1 AND done = 0",
        [capture],
    )?;
    Ok(())
}

/// Adds what one camera capture recognised, in the session's language and not foil. Returns the line.
pub fn add_capture(
    conn: &mut Connection,
    session: &Session,
    found: &Match,
    frame: &[u8],
    capture: Option<i64>,
) -> Result<i64> {
    let tx = conn.transaction()?;
    let line = match &found.printing {
        Some(printing) => add_certain(&tx, session, printing, &session.language, false)?.0,
        None => {
            let ids: Vec<&String> = found.candidates.iter().map(|(id, _)| id).collect();
            let read_name: String = found
                .candidates
                .first()
                .map(|(_, name)| name.chars().take(200).collect())
                .unwrap_or_default();
            let now = timestamp();
            tx.execute(
                "INSERT INTO scan_line(uuid, session_id, language, foil, condition, needs_confirmation, candidates, \
                 read_name, frame, created_at, updated_at) VALUES (?1, ?2, ?3, 0, ?4, 1, ?5, ?6, ?7, ?8, ?8)",
                params![
                    uuid4(),
                    session.id,
                    session.language,
                    session.condition,
                    serde_json::to_string(&ids).unwrap_or_else(|_| "[]".into()),
                    read_name,
                    frame,
                    now
                ],
            )?;
            tx.last_insert_rowid()
        }
    };
    if let Some(capture) = capture {
        tx.execute(
            "UPDATE scan_capture SET line_id = ?2, done = 1 WHERE id = ?1",
            [capture, line],
        )?;
    }
    tx.commit()?;
    Ok(line)
}

/// The Search button: one copy of a printing picked by hand.
pub fn add_manual(
    conn: &mut Connection,
    session: &Session,
    printing: &str,
    language: Language,
    foil: bool,
) -> Result<i64> {
    let tx = conn.transaction()?;
    let (line, _) = add_certain(&tx, session, printing, language.code(), foil)?;
    tx.commit()?;
    Ok(line)
}

/// Takes back the last copy of a line, the whole line when it is the only one.
pub fn undo(conn: &Connection, line: &Line) -> Result<Option<i64>> {
    if line.quantity > 1 {
        conn.execute(
            "UPDATE scan_line SET quantity = quantity - 1, updated_at = ?2 WHERE id = ?1",
            params![line.id, timestamp()],
        )?;
        Ok(Some(line.id))
    } else {
        conn.execute("DELETE FROM scan_line WHERE id = ?1", [line.id])?;
        Ok(None)
    }
}

/// The fields of a line the owner may change.
#[derive(Debug, Default)]
pub struct LineChanges {
    pub foil: Option<bool>,
    pub condition: Option<Condition>,
    pub language: Option<Language>,
    pub quantity: Option<i64>,
}

/// Edits a draft line from the toast or the review screen. Returns the surviving line (`None` if deleted).
pub fn update_line(
    conn: &mut Connection,
    mut line: Line,
    changes: LineChanges,
) -> Result<Option<i64>> {
    let tx = conn.transaction()?;
    if changes.quantity.is_some_and(|q| q <= 0) {
        tx.execute("DELETE FROM scan_line WHERE id = ?1", [line.id])?;
        tx.commit()?;
        return Ok(None);
    }
    if let Some(foil) = changes.foil {
        line.foil = foil;
    }
    if let Some(condition) = changes.condition {
        line.condition = condition.code().into();
    }
    if let Some(language) = changes.language {
        line.language = language.code().into();
    }
    if let Some(quantity) = changes.quantity {
        line.quantity = quantity;
    }
    let id = merge_or_save(&tx, &line)?;
    tx.commit()?;
    Ok(Some(id))
}

/// Resolves an uncertain line with the printing, language, finish and condition the owner picked.
pub fn confirm_line(
    conn: &mut Connection,
    mut line: Line,
    printing: &str,
    language: Language,
    foil: bool,
    condition: &str,
) -> Result<i64> {
    let tx = conn.transaction()?;
    line.printing_id = Some(printing.to_owned());
    line.language = language.code().into();
    line.foil = foil;
    line.condition = condition.to_owned();
    line.needs_confirmation = false;
    tx.execute(
        "UPDATE scan_line SET frame = NULL, candidates = '[]' WHERE id = ?1",
        [line.id],
    )?;
    let id = merge_or_save(&tx, &line)?;
    tx.commit()?;
    Ok(id)
}

/// Deletes an open session with its lines and captures; a saved one raises `AlreadySaved`. `Ok(false)`: it is gone.
pub fn discard_session(conn: &mut Connection, uuid: &str) -> Result<bool> {
    let tx = conn.transaction()?;
    let Some(session) = session(&tx, uuid)? else {
        return Ok(false);
    };
    if session.saved {
        return Err(ScanError::AlreadySaved);
    }
    tx.execute("DELETE FROM scan_session WHERE id = ?1", [session.id])?;
    tx.commit()?;
    Ok(true)
}

/// Writes the draft into the collection. Returns the copies saved, `None` when the session is gone.
pub fn save_session(conn: &mut Connection, uuid: &str) -> Result<Option<i64>> {
    let tx = conn.transaction()?;
    let Some(session) = session(&tx, uuid)? else {
        return Ok(None);
    };
    if session.saved {
        return Err(ScanError::AlreadySaved);
    }
    let all = lines(&tx, session.id)?;
    if all.iter().any(|l| l.needs_confirmation) {
        return Err(ScanError::NeedsConfirmation);
    }
    let mut saved = 0;
    // oldest first: the stacks are started in the order the cards were scanned
    for line in all.iter().rev() {
        let (Some(printing), Some(condition), Some(language)) = (
            &line.printing_id,
            Condition::from_code(&line.condition),
            Language::from_code(&line.language),
        ) else {
            continue;
        };
        items::add_scanned(
            &tx,
            printing,
            condition,
            language,
            line.foil,
            line.quantity,
            session.lot_id,
        )
        .map_err(|e| match e {
            ItemError::Db(crate::Error::Db(e)) => ScanError::Db(e),
            _ => ScanError::TooMany,
        })?;
        saved += line.quantity;
    }
    tx.execute(
        "UPDATE scan_session SET status = ?2, updated_at = ?3 WHERE id = ?1",
        params![session.id, ScanStatus::Saved.code(), timestamp()],
    )?;
    sync::log(&tx, Level::Ok, &format!("Camera scan: {saved} cards saved"))?;
    tx.commit()?;
    Ok(Some(saved))
}
