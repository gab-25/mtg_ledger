//! The `?game=` query parameter: accepted and ignored for Magic, `404 not_found` for any other game.

use axum::extract::FromRequestParts;
use axum::http::request::Parts;

use super::errors::ApiError;

pub struct GameParam;

impl<S: Send + Sync> FromRequestParts<S> for GameParam {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, ApiError> {
        let game = parts.uri.query().and_then(|q| {
            url::form_urlencoded::parse(q.as_bytes())
                .find(|(k, _)| k == "game")
                .map(|(_, v)| v.into_owned())
        });
        match game.as_deref() {
            None | Some("mtg") => Ok(GameParam),
            Some(_) => Err(ApiError::NotFound),
        }
    }
}
