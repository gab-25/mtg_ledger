//! The local HTTP API the UI talks to: same-origin, Django-style session/CSRF and DRF-style errors.

pub mod account;
pub mod auth;
pub mod catalog;
pub mod catalog_update;
pub mod collection;
pub mod errors;
pub mod images;
pub mod locations;
pub mod media;
pub mod orders;
pub mod overview;
pub mod purchases;
pub mod reports;
pub mod repricing;
pub mod sale;
pub mod saved_views;
pub mod scan;
pub mod ship;
pub mod shipments;
pub mod static_ui;
pub mod sync;
pub mod sync_run;

use std::net::SocketAddr;
use std::path::PathBuf;

use axum::extract::DefaultBodyLimit;
use axum::middleware::from_fn_with_state;
use axum::routing::{get, patch, post, put};
use axum::Router;
use tokio::task::JoinHandle;

pub use auth::LaunchTicket;
pub use errors::ApiError;

use crate::catalog::job::CatalogJob;
use crate::images::ImageCache;
use crate::sync::job::SyncJobs;
use crate::{Db, Error, Result};

#[derive(Clone)]
pub struct AppState {
    pub db: Db,
    pub catalog_job: CatalogJob,
    pub sync_jobs: SyncJobs,
    pub launch: LaunchTicket,
    pub images: ImageCache,
    /// Where uploaded files (purchase attachments) live; `/media/` serves them.
    pub media_dir: PathBuf,
    /// The app's data directory: the recognition index lives under `vision/`.
    pub data_dir: PathBuf,
    pub ui_dir: Option<PathBuf>,
    /// The CardTrader API base URL (tests point it at a mock server).
    pub ct_api_base: String,
}

async fn api_not_found() -> ApiError {
    ApiError::NotFound
}

pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .route("/auth/csrf/", get(account::csrf))
        .route("/me/", get(account::me))
        .route("/account/profile/", put(account::profile))
        .route(
            "/account/settings/",
            get(account::settings).put(account::update_settings),
        )
        .route(
            "/account/cardtrader/",
            get(account::cardtrader)
                .put(account::set_cardtrader)
                .delete(account::clear_cardtrader),
        )
        .route("/images/{id}/{size}", get(images::image))
        .route("/choices/", get(collection::choices))
        .route("/collection/bulk/", post(collection::bulk))
        .route(
            "/collection/import/",
            get(collection::import_columns)
                .post(collection::import)
                .layer(DefaultBodyLimit::max(collection::IMPORT_LIMIT)),
        )
        .route("/collection/export/", get(collection::export))
        .route("/locations/", get(locations::list).post(locations::create))
        .route("/locations/suggest/", get(locations::suggest))
        .route(
            "/locations/{id}/",
            patch(locations::update).delete(locations::delete),
        )
        .route(
            "/collection/views/",
            get(saved_views::list).post(saved_views::create),
        )
        .route(
            "/collection/views/{id}/",
            patch(saved_views::update).delete(saved_views::delete),
        )
        .route("/collection/", get(collection::list).post(collection::add))
        .route(
            "/collection/{id}/",
            get(collection::item)
                .put(collection::update)
                .delete(collection::delete),
        )
        .route("/listings/", get(sale::list))
        .route("/listings/bulk/", post(sale::bulk))
        .route(
            "/listings/{item_id}/",
            get(sale::item).put(sale::save).delete(sale::delete),
        )
        .route("/orders/", get(orders::list))
        .route("/orders/ship/", get(ship::status).post(ship::start))
        .route("/orders/pick-list/", get(orders::pick_list))
        .route("/orders/slips/", get(orders::slips))
        .route("/orders/{id}/", get(orders::order))
        .route("/orders/{id}/items/{item_id}/", patch(orders::order_item))
        .route("/orders/{id}/pack/", post(orders::pack))
        .route("/orders/{id}/unpack/", post(orders::unpack))
        .route("/orders/{id}/issue/", post(orders::issue))
        .route("/overview/", get(overview::overview))
        .route("/reports/", get(reports::report))
        .route("/reports/sets.csv", get(reports::sets_csv))
        .route("/shipments/", get(shipments::list))
        .route("/shipments/{id}/", patch(shipments::update))
        .route("/sync/", get(sync::page))
        .route("/sync/run/", get(sync_run::status).post(sync_run::start))
        .route("/sync/conflicts/{id}/resolve/", post(sync::resolve))
        .route(
            "/repricing/rules/",
            get(repricing::rules).post(repricing::create_rule),
        )
        .route("/repricing/rules/reorder/", post(repricing::reorder))
        .route("/repricing/rules/preview/", post(repricing::rule_preview))
        .route(
            "/repricing/rules/{id}/",
            patch(repricing::update_rule).delete(repricing::delete_rule),
        )
        .route("/repricing/preview/", get(repricing::preview))
        .route("/repricing/run/", post(repricing::run))
        .route("/repricing/runs/", get(repricing::runs))
        .route("/repricing/runs/{id}/", get(repricing::run_detail))
        .route("/repricing/quote/", get(repricing::quote))
        .route("/repricing/adhoc/", post(repricing::adhoc))
        .route("/purchases/", get(purchases::list).post(purchases::create))
        .route("/purchases/next-code/", get(purchases::next_code))
        .route(
            "/purchases/{id}/",
            get(purchases::detail)
                .patch(purchases::update)
                .delete(purchases::delete),
        )
        .route(
            "/purchases/{id}/attachments/",
            post(purchases::upload).layer(DefaultBodyLimit::max(purchases::UPLOAD_LIMIT)),
        )
        .route(
            "/purchases/{id}/attachments/{aid}/",
            get(purchases::attachment).delete(purchases::delete_attachment),
        )
        .route("/purchases/{id}/list/", post(purchases::list_lot))
        .route("/scan/setup/", get(scan::setup))
        .route("/scan/sessions/", get(scan::sessions).post(scan::start))
        .route(
            "/scan/sessions/{uuid}/",
            get(scan::session_detail)
                .patch(scan::session_detail)
                .delete(scan::session_detail),
        )
        .route(
            "/scan/sessions/{uuid}/captures/",
            post(scan::captures).layer(DefaultBodyLimit::max(scan::CAPTURE_LIMIT)),
        )
        .route("/scan/sessions/{uuid}/search/", get(scan::search))
        .route("/scan/sessions/{uuid}/manual/", post(scan::manual))
        .route("/scan/sessions/{uuid}/review/", get(scan::review))
        .route("/scan/sessions/{uuid}/save/", post(scan::save))
        .route("/scan/lines/{uuid}/", patch(scan::line_detail))
        .route("/scan/lines/{uuid}/undo/", post(scan::line_undo))
        .route("/scan/lines/{uuid}/confirm/", post(scan::line_confirm))
        .route("/scan/lines/{uuid}/frame.jpg", get(scan::line_frame))
        .route("/catalog/", get(catalog::catalog))
        .route("/catalog/categories/", get(catalog::categories))
        .route(
            "/catalog/update/",
            get(catalog_update::status).post(catalog_update::start),
        )
        .fallback(api_not_found)
        .layer(from_fn_with_state(state.clone(), auth::guard));

    // uploaded files: the same session as the API, the same origin as the UI
    let media = Router::new()
        .route("/media/{*path}", get(media::serve))
        .route_layer(from_fn_with_state(state.clone(), auth::guard));

    let mut app = Router::new()
        .route("/launch", get(auth::launch))
        .nest("/api", api)
        .merge(media);
    app = match &state.ui_dir {
        Some(dir) => static_ui::mount(app, dir),
        None => app.fallback(api_not_found),
    };
    app.with_state(state)
}

/// Binds `addr` (port 0 picks a free one) and serves in the background; returns the bound address.
pub async fn serve(state: AppState, addr: SocketAddr) -> Result<(SocketAddr, JoinHandle<()>)> {
    if !addr.ip().is_loopback() {
        return Err(Error::Source(format!(
            "refusing to bind non-loopback address {addr}"
        )));
    }
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|e| Error::Source(format!("cannot bind {addr}: {e}")))?;
    let bound = listener
        .local_addr()
        .map_err(|e| Error::Source(e.to_string()))?;
    let app = router(state);
    let handle = tokio::spawn(async move {
        if let Err(e) = axum::serve(listener, app).await {
            eprintln!("server stopped: {e}");
        }
    });
    Ok((bound, handle))
}
