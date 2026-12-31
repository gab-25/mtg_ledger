//! API errors in the format of the Django REST framework the UI already understands.

use std::collections::HashMap;

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;

#[derive(Debug)]
pub enum ApiError {
    NotFound,
    /// 400 `on_sale`: the item still has a live market listing.
    OnSale,
    /// 409; the body carries the detail string (handlers that also report the job status build their own body).
    Busy(String),
    /// 409 `blocked`: the action is not possible right now.
    Blocked(String),
    /// 400 with one list of messages per field.
    Invalid(HashMap<String, Vec<String>>),
    NotAuthenticated,
    CsrfFailed,
    /// 409 `closed`: the scan session was already saved.
    Closed,
    /// 503 `service_missing`: something the action needs is not there (yet).
    ServiceMissing(String),
    /// 502 `bad_gateway`: an outside service did not answer as needed.
    BadGateway(String),
    /// 415 `unsupported_media_type`: the request body is not of the kind the endpoint reads.
    UnsupportedMediaType(String),
    /// 400 `parse_error`: the JSON body does not parse.
    ParseError,
    Internal(String),
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        match self {
            ApiError::NotFound => detail(StatusCode::NOT_FOUND, "Not found.", "not_found"),
            ApiError::OnSale => detail(
                StatusCode::BAD_REQUEST,
                "Remove this card from sale and sync before deleting it.",
                "on_sale",
            ),
            ApiError::Busy(msg) => detail(StatusCode::CONFLICT, &msg, "busy"),
            ApiError::Blocked(msg) => detail(StatusCode::CONFLICT, &msg, "blocked"),
            ApiError::Invalid(fields) => (StatusCode::BAD_REQUEST, Json(fields)).into_response(),
            ApiError::NotAuthenticated => detail(
                StatusCode::FORBIDDEN,
                "Authentication credentials were not provided.",
                "not_authenticated",
            ),
            ApiError::CsrfFailed => detail(StatusCode::FORBIDDEN, "CSRF Failed.", "csrf_failed"),
            ApiError::Closed => detail(
                StatusCode::CONFLICT,
                "This scan session was already saved.",
                "closed",
            ),
            ApiError::ServiceMissing(msg) => {
                detail(StatusCode::SERVICE_UNAVAILABLE, &msg, "service_missing")
            }
            ApiError::BadGateway(msg) => detail(StatusCode::BAD_GATEWAY, &msg, "bad_gateway"),
            ApiError::UnsupportedMediaType(kind) => detail(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                &format!("Unsupported media type \"{kind}\" in request."),
                "unsupported_media_type",
            ),
            ApiError::ParseError => detail(
                StatusCode::BAD_REQUEST,
                "JSON parse error - the request body is not valid JSON.",
                "parse_error",
            ),
            ApiError::Internal(msg) => {
                eprintln!("internal error: {msg}");
                detail(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "Internal server error.",
                    "server",
                )
            }
        }
    }
}

fn detail(status: StatusCode, detail: &str, code: &str) -> Response {
    (status, Json(json!({"detail": detail, "code": code}))).into_response()
}

impl From<crate::Error> for ApiError {
    fn from(e: crate::Error) -> Self {
        ApiError::Internal(e.to_string())
    }
}

impl From<rusqlite::Error> for ApiError {
    fn from(e: rusqlite::Error) -> Self {
        ApiError::Internal(e.to_string())
    }
}
