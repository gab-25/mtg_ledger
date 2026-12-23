//! The HTTP client shared by the catalog sources.

use std::time::Duration;

/// Longest silence tolerated on a connection before the request fails; not a cap on the total download time.
const READ_TIMEOUT: Duration = Duration::from_secs(60);

pub fn client() -> reqwest::Client {
    client_with(READ_TIMEOUT)
}

pub fn client_with(read_timeout: Duration) -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(concat!("mtg-ledger/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(30))
        .read_timeout(read_timeout)
        .build()
        .expect("http client")
}
