//! `/api/purchases/`: the lots of cards the user bought, their attachments and listing their unlisted copies
//! (`ledger/api/purchases.py`). Attachments are files under the media directory, served by `/media/`.

use std::collections::HashMap;
use std::path::Path as FsPath;

use axum::body::Bytes;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use rand::RngCore;
use serde_json::{json, Value};

use super::collection::blocking;
use super::{ApiError, AppState};
use crate::collection::items::FieldErrors;
use crate::domain::Market;
use crate::purchases::{self, LotForm};
use crate::sale::listings;

/// The largest attachment.
pub const ATTACHMENT_MAX_BYTES: usize = 10 * 1024 * 1024;
/// What a request may carry: the file plus the multipart framing, so a too big file reaches the validator.
pub const UPLOAD_LIMIT: usize = ATTACHMENT_MAX_BYTES + 1024 * 1024;
const NAME_MAX: usize = 200;

fn id_of(id: &str) -> Result<i64, ApiError> {
    id.parse().map_err(|_| ApiError::NotFound)
}

fn body_of(bytes: &Bytes) -> Value {
    serde_json::from_slice(bytes).unwrap_or(Value::Null)
}

fn message(level: &str, text: String) -> Value {
    json!({"level": level, "text": text})
}

fn done(status: StatusCode, messages: Vec<Value>, extra: Value) -> Response {
    let mut body = json!({"messages": messages});
    if let (Some(out), Some(more)) = (body.as_object_mut(), extra.as_object()) {
        out.extend(more.clone());
    }
    (status, Json(body)).into_response()
}

fn plural(n: i64, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

/// `GET /api/purchases/`.
pub async fn list(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    let body = blocking(&state, move |conn| Ok(purchases::list(conn, &params)?)).await?;
    Ok(Json(body))
}

/// `POST /api/purchases/`.
pub async fn create(State(state): State<AppState>, bytes: Bytes) -> Result<Response, ApiError> {
    let form = LotForm::for_create(&body_of(&bytes)).map_err(ApiError::Invalid)?;
    let (id, code) = blocking(&state, move |conn| Ok(purchases::create(conn, &form)?)).await?;
    Ok(done(
        StatusCode::CREATED,
        vec![message("success", format!("Purchase {code} recorded."))],
        json!({"id": id, "code": code}),
    ))
}

/// `GET /api/purchases/next-code/`.
pub async fn next_code(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let code = blocking(&state, |conn| Ok(purchases::next_code(conn)?)).await?;
    Ok(Json(json!({"code": code})))
}

/// `GET /api/purchases/{id}/`.
pub async fn detail(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let id = id_of(&id)?;
    let body = blocking(&state, move |conn| match purchases::lot(conn, id)? {
        Some(lot) => Ok(lot.detail(conn)?),
        None => Err(ApiError::NotFound),
    })
    .await?;
    Ok(Json(body))
}

/// `PATCH /api/purchases/{id}/`.
pub async fn update(
    State(state): State<AppState>,
    Path(id): Path<String>,
    bytes: Bytes,
) -> Result<Response, ApiError> {
    let id = id_of(&id)?;
    let body = body_of(&bytes);
    let code = blocking(&state, move |conn| {
        let form = LotForm::for_update(conn, id, &body)?
            .ok_or(ApiError::NotFound)?
            .map_err(ApiError::Invalid)?;
        purchases::update(conn, id, &form)?.ok_or(ApiError::NotFound)
    })
    .await?;
    Ok(done(
        StatusCode::OK,
        vec![message("success", format!("Purchase {code} saved."))],
        json!({}),
    ))
}

/// `DELETE /api/purchases/{id}/`: the items stay without a lot; the files of the attachments go.
pub async fn delete(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    let id = id_of(&id)?;
    let (code, files) = blocking(&state, move |conn| {
        purchases::delete(conn, id)?.ok_or(ApiError::NotFound)
    })
    .await?;
    for file in files {
        remove_file(&state.media_dir, &file).await;
    }
    Ok(done(
        StatusCode::OK,
        vec![message("success", format!("Purchase {code} deleted."))],
        json!({}),
    ))
}

// ---- attachments ----

fn file_error(message: &str) -> ApiError {
    ApiError::Invalid(FieldErrors::from([("file".into(), vec![message.into()])]))
}

/// PDF or an image (PNG, JPEG, GIF, WebP), by its first bytes.
fn has_known_signature(head: &[u8]) -> bool {
    head.starts_with(b"%PDF")
        || head.starts_with(b"\x89PNG\r\n\x1a\n")
        || head.starts_with(b"\xff\xd8\xff")
        || head.starts_with(b"GIF87a")
        || head.starts_with(b"GIF89a")
        || (head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP")
}

/// The uploaded name's last path component, at most `NAME_MAX` characters, "attachment" when empty.
fn display_name(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let name: String = base.chars().take(NAME_MAX).collect();
    if name.is_empty() {
        "attachment".into()
    } else {
        name
    }
}

/// The extension (with its dot) that goes with the file signature; `has_known_signature` has accepted `head`.
fn extension_for(head: &[u8]) -> &'static str {
    if head.starts_with(b"%PDF") {
        ".pdf"
    } else if head.starts_with(b"\x89PNG") {
        ".png"
    } else if head.starts_with(b"\xff\xd8\xff") {
        ".jpg"
    } else if head.starts_with(b"GIF8") {
        ".gif"
    } else {
        ".webp"
    }
}

/// A random version 4 UUID as 32 hexadecimal digits.
fn uuid4_hex() -> String {
    let mut bytes = [0u8; 16];
    rand::rng().fill_bytes(&mut bytes);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Writes `bytes` to `dir/file`, through a temporary file renamed once complete.
async fn write_atomically(dir: &FsPath, file: &str, bytes: &[u8]) -> std::io::Result<()> {
    tokio::fs::create_dir_all(dir).await?;
    let tmp = dir.join(format!(".{file}.tmp"));
    let result = async {
        tokio::fs::write(&tmp, bytes).await?;
        tokio::fs::rename(&tmp, dir.join(file)).await
    }
    .await;
    if result.is_err() {
        let _ = tokio::fs::remove_file(&tmp).await;
    }
    result
}

/// Deletes a stored file (a path relative to the media directory); one already gone is fine.
async fn remove_file(media: &FsPath, file: &str) {
    if let Some(path) = super::media::resolve(media, file) {
        let _ = tokio::fs::remove_file(path).await;
    }
}

/// `POST /api/purchases/{id}/attachments/`: the multipart field `file`.
pub async fn upload(
    State(state): State<AppState>,
    Path(id): Path<String>,
    mut multipart: Multipart,
) -> Result<Response, ApiError> {
    let id = id_of(&id)?;
    blocking(&state, move |conn| {
        purchases::lot(conn, id)?
            .map(|_| ())
            .ok_or(ApiError::NotFound)
    })
    .await?;
    let unreadable = |e: axum::extract::multipart::MultipartError| {
        if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
            file_error("The file must be at most 10 MB.")
        } else {
            file_error("The upload could not be read.")
        }
    };
    let mut upload = None;
    while let Some(field) = multipart.next_field().await.map_err(unreadable)? {
        if field.name() == Some("file") && field.file_name().is_some() {
            let name = field.file_name().unwrap_or("").to_owned();
            upload = Some((name, field.bytes().await.map_err(unreadable)?));
        }
    }
    let Some((raw_name, bytes)) = upload else {
        return Err(file_error("No file was submitted."));
    };
    if bytes.is_empty() {
        return Err(file_error("The submitted file is empty."));
    }
    if bytes.len() > ATTACHMENT_MAX_BYTES {
        return Err(file_error("The file must be at most 10 MB."));
    }
    if !has_known_signature(&bytes[..bytes.len().min(16)]) {
        return Err(file_error(
            "Upload a PDF or an image (PNG, JPEG, GIF or WebP).",
        ));
    }
    let name = display_name(&raw_name);
    let file = format!("{}{}", uuid4_hex(), extension_for(&bytes));
    write_atomically(&state.media_dir.join("purchases"), &file, &bytes)
        .await
        .map_err(|e| ApiError::Internal(format!("cannot store the attachment: {e}")))?;
    let stored = format!("purchases/{file}");
    let (stored_for_db, name_for_db) = (stored.clone(), name.clone());
    let saved = blocking(&state, move |conn| {
        Ok(purchases::add_attachment(
            conn,
            id,
            &stored_for_db,
            &name_for_db,
        )?)
    })
    .await;
    match saved {
        Ok(attachment) => Ok(done(
            StatusCode::CREATED,
            vec![message("success", format!("Attached {name}."))],
            json!({"attachment": attachment.json()}),
        )),
        Err(e) => {
            remove_file(&state.media_dir, &stored).await;
            Err(e)
        }
    }
}

/// `GET /api/purchases/{id}/attachments/{aid}/`.
pub async fn attachment(
    State(state): State<AppState>,
    Path((id, aid)): Path<(String, String)>,
) -> Result<Json<Value>, ApiError> {
    let (id, aid) = (id_of(&id)?, id_of(&aid)?);
    let found = blocking(&state, move |conn| {
        Ok(purchases::attachment(conn, id, aid)?)
    })
    .await?;
    Ok(Json(found.ok_or(ApiError::NotFound)?.json()))
}

/// `DELETE /api/purchases/{id}/attachments/{aid}/`: the attachment and its file.
pub async fn delete_attachment(
    State(state): State<AppState>,
    Path((id, aid)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let (id, aid) = (id_of(&id)?, id_of(&aid)?);
    let found = blocking(&state, move |conn| {
        let found = purchases::attachment(conn, id, aid)?.ok_or(ApiError::NotFound)?;
        purchases::remove_attachment(conn, aid)?;
        Ok(found)
    })
    .await?;
    remove_file(&state.media_dir, &found.file).await;
    Ok(done(
        StatusCode::OK,
        vec![message("success", format!("Removed {}.", found.name))],
        json!({}),
    ))
}

// ---- listing ----

/// `POST /api/purchases/{id}/list/`: the lot's unlisted items on `markets`.
pub async fn list_lot(
    State(state): State<AppState>,
    Path(id): Path<String>,
    bytes: Bytes,
) -> Result<Response, ApiError> {
    let id = id_of(&id)?;
    let body = body_of(&bytes);
    let (code, markets, listed, waiting) = blocking(&state, move |conn| {
        let lot = purchases::lot(conn, id)?.ok_or(ApiError::NotFound)?;
        let mut errors = FieldErrors::new();
        let markets: Vec<Market> = listings::markets_field(&body, "markets", &mut errors);
        if markets.is_empty() && errors.is_empty() {
            purchases::markets_required(&mut errors);
        }
        if !errors.is_empty() {
            return Err(ApiError::Invalid(errors));
        }
        let (listed, waiting) = purchases::list_unlisted(conn, id, &markets)?;
        Ok((lot.code, markets, listed, waiting))
    })
    .await?;
    if listed == 0 {
        return Ok(done(
            StatusCode::OK,
            vec![message(
                "warning",
                format!("Nothing to list: every item of {code} is listed."),
            )],
            json!({"count": 0}),
        ));
    }
    let places: Vec<&str> = markets.iter().map(|m| m.label()).collect();
    let mut messages = vec![message(
        "success",
        format!(
            "Listed {} of {code} on {}.",
            plural(listed, "item"),
            places.join(" and ")
        ),
    )];
    if waiting > 0 {
        messages.push(message(
            "warning",
            format!(
                "{} will be priced at the next sync from the market.",
                plural(waiting, "item")
            ),
        ));
    }
    Ok(done(StatusCode::OK, messages, json!({"count": listed})))
}
