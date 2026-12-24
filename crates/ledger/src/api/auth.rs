//! Local access: a one-shot launch ticket exchanged for a session cookie, plus the CSRF check the UI already speaks.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::extract::{Query, Request, State};
use axum::http::header::{COOKIE, LOCATION, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use rand::RngCore;
use subtle::ConstantTimeEq;

use super::errors::ApiError;
use super::AppState;

pub const SESSION_COOKIE: &str = "ledger_session";
pub const CSRF_COOKIE: &str = "csrftoken";
const CSRF_HEADER: &str = "x-csrftoken";

pub fn random_token() -> String {
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn same(a: &str, b: &str) -> bool {
    a.as_bytes().ct_eq(b.as_bytes()).into()
}

/// The ticket handed to the shell once, and the session it is exchanged for.
#[derive(Clone)]
pub struct LaunchTicket {
    inner: Arc<Mutex<Tokens>>,
}

struct Tokens {
    ticket: Option<String>,
    session: Option<String>,
}

impl LaunchTicket {
    /// Returns the ticket holder and the plain ticket, to be passed to the shell.
    pub fn new() -> (LaunchTicket, String) {
        let ticket = random_token();
        let holder = LaunchTicket {
            inner: Arc::new(Mutex::new(Tokens {
                ticket: Some(ticket.clone()),
                session: None,
            })),
        };
        (holder, ticket)
    }

    /// Consumes the ticket when it matches and returns the new session token.
    fn redeem(&self, presented: &str) -> Option<String> {
        let mut t = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let ok = t.ticket.as_deref().is_some_and(|k| same(k, presented));
        if !ok {
            return None;
        }
        t.ticket = None;
        let session = random_token();
        t.session = Some(session.clone());
        Some(session)
    }

    fn session_is(&self, presented: &str) -> bool {
        let t = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        t.session.as_deref().is_some_and(|s| same(s, presented))
    }
}

impl Default for LaunchTicket {
    fn default() -> Self {
        LaunchTicket::new().0
    }
}

pub fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v.to_string())
}

pub fn csrf_cookie_header(token: &str) -> HeaderValue {
    HeaderValue::from_str(&format!("{CSRF_COOKIE}={token}; SameSite=Strict; Path=/"))
        .expect("hex token")
}

pub async fn launch(
    State(state): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let session = q.get("ticket").and_then(|t| state.launch.redeem(t));
    let Some(session) = session else {
        return ApiError::NotAuthenticated.into_response();
    };
    // TODO(plan 2): land on the overview once its endpoint exists.
    let mut res = (StatusCode::FOUND, [(LOCATION, "/mtg/catalog")]).into_response();
    let h = res.headers_mut();
    h.append(
        SET_COOKIE,
        HeaderValue::from_str(&format!(
            "{SESSION_COOKIE}={session}; HttpOnly; SameSite=Strict; Path=/"
        ))
        .expect("hex token"),
    );
    h.append(SET_COOKIE, csrf_cookie_header(&random_token()));
    res
}

/// Guards everything under `/api/`: valid session first, then CSRF on unsafe methods.
pub async fn guard(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let headers = req.headers();
    let authenticated =
        cookie(headers, SESSION_COOKIE).is_some_and(|s| state.launch.session_is(&s));
    if !authenticated {
        return ApiError::NotAuthenticated.into_response();
    }
    let safe = matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    if !safe {
        let from_cookie = cookie(headers, CSRF_COOKIE);
        let from_header = headers.get(CSRF_HEADER).and_then(|v| v.to_str().ok());
        match (from_cookie, from_header) {
            (Some(c), Some(h)) if !c.is_empty() && same(&c, h) => {}
            _ => return ApiError::CsrfFailed.into_response(),
        }
    }
    next.run(req).await
}
