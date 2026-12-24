//! The built React UI, served from the same origin with the single-page-app fallback.

use std::path::Path;

use axum::Router;
use tower_http::services::{ServeDir, ServeFile};

use super::AppState;

/// Anything that is not `/api/*` or `/launch` serves the matching file, or `index.html` when there is none.
pub fn mount(router: Router<AppState>, ui_dir: &Path) -> Router<AppState> {
    let spa = ServeDir::new(ui_dir).fallback(ServeFile::new(ui_dir.join("index.html")));
    router.fallback_service(spa)
}
