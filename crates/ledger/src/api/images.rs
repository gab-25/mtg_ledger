//! `GET /api/images/{printing_id}/{normal|large}`: the card image, cached on disk after the first view.

use axum::extract::{Path, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use rusqlite::OptionalExtension;

use super::{ApiError, AppState};

pub async fn image(
    State(state): State<AppState>,
    Path((id, size)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let column = match size.as_str() {
        "normal" => "image_url",
        "large" => "image_large_url",
        _ => return Err(ApiError::NotFound),
    };
    let db = state.db.clone();
    let url: Option<String> = tokio::task::spawn_blocking(move || {
        db.with(|c| {
            Ok(c.query_row(
                &format!("SELECT {column} FROM printing WHERE id = ?1"),
                [&id],
                |r| r.get(0),
            )
            .optional()?)
        })
    })
    .await
    .map_err(|e| ApiError::Internal(e.to_string()))??;
    let url = url.filter(|u| !u.is_empty()).ok_or(ApiError::NotFound)?;
    let (bytes, content_type) = state.images.get(&url).await?.ok_or(ApiError::NotFound)?;
    Ok((
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "private, max-age=86400"),
        ],
        bytes,
    )
        .into_response())
}
