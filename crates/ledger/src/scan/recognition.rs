//! Turn what the vision index answered into catalog printings (`ledger/recognition.py`).

use std::collections::HashMap;

use rusqlite::{Connection, Result};

use crate::vision::recognize::{Outcome, OutcomeKind};

/// What a photo shows. `printing` is set only for a unique, certain match; `candidates` are `(id, name)` ordered by
/// visual similarity.
#[derive(Debug, PartialEq, Eq)]
pub struct Match {
    pub printing: Option<String>,
    pub candidates: Vec<(String, String)>,
    pub reason: Reason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Ok,
    Ambiguous,
    NotFound,
    NoCard,
}

/// The printing carries `name`, a line's `read_name` (for a split card, its front face). Magic's suffixes (tokens,
/// versions, art series) tell printings apart: never stripped.
pub fn same_name(printing_name: &str, name: &str) -> bool {
    let a = printing_name.to_lowercase();
    let b = name.trim().to_lowercase();
    a == b || a.split(" // ").next() == Some(b.as_str())
}

/// The printings of the catalog behind a recognition answer. Ids the catalog no longer has are dropped; a certain
/// id that is gone leaves its candidates to confirm.
pub fn match_outcome(conn: &Connection, outcome: Outcome) -> Result<Match> {
    let nothing = |reason| Match {
        printing: None,
        candidates: Vec::new(),
        reason,
    };
    match outcome.outcome {
        // not_found: nothing is close to the photo, its candidates are unrelated nearest entries: show none
        OutcomeKind::NoCard => return Ok(nothing(Reason::NoCard)),
        OutcomeKind::NotFound => return Ok(nothing(Reason::NotFound)),
        _ => {}
    }
    let mut names: HashMap<String, String> = HashMap::new();
    let mut stmt = conn.prepare_cached("SELECT name FROM printing WHERE id = ?1")?;
    for id in &outcome.candidates {
        if names.contains_key(id) {
            continue;
        }
        if let Some(name) = stmt
            .query_row([id], |r| r.get::<_, String>(0))
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                e => Err(e),
            })?
        {
            names.insert(id.clone(), name);
        }
    }
    let candidates: Vec<(String, String)> = outcome
        .candidates
        .iter()
        .filter_map(|id| names.get(id).map(|n| (id.clone(), n.clone())))
        .collect();
    if outcome.outcome == OutcomeKind::Ok {
        if let Some(id) = outcome.product_id.filter(|id| names.contains_key(id)) {
            return Ok(Match {
                printing: Some(id),
                candidates,
                reason: Reason::Ok,
            });
        }
    }
    let reason = if candidates.is_empty() {
        Reason::NotFound
    } else {
        Reason::Ambiguous
    };
    Ok(Match {
        printing: None,
        candidates,
        reason,
    })
}
