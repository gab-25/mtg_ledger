use std::sync::Arc;

use ledger::sync::driver::{MarketDriver, TabId};
use ledger::sync::fake::{FakeDriver, FakeOptions};
use ledger::sync::session::*;
use ledger::sync::types::MarketCode;
use ledger::Error;
use serde_json::{json, Value};
use tokio::time::Instant;

const HOME: &str = "create https://www.cardmarket.com/en/Magic";

fn fake(opts: FakeOptions) -> (FakeDriver, Arc<dyn MarketDriver>) {
    let d = FakeDriver::new(opts);
    let a: Arc<dyn MarketDriver> = Arc::new(d.clone());
    (d, a)
}

fn msg(e: Error) -> String {
    e.to_string()
}

fn ms(start: Instant) -> u128 {
    start.elapsed().as_millis()
}

#[tokio::test(start_paused = true)]
async fn always_works_in_a_window_of_its_own() {
    let (d, a) = fake(FakeOptions::default());
    let s = open_session(a, MarketCode::Cm).await.unwrap();
    assert_eq!(s.tab, TabId(99));
    s.release(None).await;
    assert_eq!(d.calls(), [HOME, "remove 99"]);
}

#[tokio::test(start_paused = true)]
async fn opens_the_site_waits_for_it_and_closes_it_after() {
    let (d, a) = fake(FakeOptions {
        load_polls: 3,
        ..Default::default()
    });
    let start = Instant::now();
    let s = open_session(a, MarketCode::Cm).await.unwrap();
    assert!(d.calls().contains(&HOME.to_string()));
    assert!(ms(start) > 0);
    s.release(Some("Cardmarket answered 503")).await;
    assert_eq!(d.calls().last().unwrap(), "remove 99");
}

#[tokio::test(start_paused = true)]
async fn keeps_the_window_in_front_when_the_user_must_log_in() {
    let (d, a) = fake(FakeOptions::default());
    let s = open_session(a, MarketCode::Cm).await.unwrap();
    s.release(Some(
        "Not logged in to Cardmarket: log in in the Cardmarket window and try again.",
    ))
    .await;
    assert!(!d.calls().iter().any(|c| c.starts_with("remove")));
    assert_eq!(d.calls().last().unwrap(), "focus 99");
}

#[tokio::test(start_paused = true)]
async fn keeps_the_window_in_front_when_cloudflare_challenged_the_sync() {
    let (d, a) = fake(FakeOptions::default());
    let s = open_session(a, MarketCode::Cm).await.unwrap();
    s.release(Some(&challenged_message("Cardmarket"))).await;
    assert!(!d.calls().iter().any(|c| c.starts_with("remove")));
    assert_eq!(d.calls().last().unwrap(), "focus 99");
}

#[tokio::test(start_paused = true)]
async fn waits_for_cloudflares_check_to_pass_by_itself() {
    let (d, a) = fake(FakeOptions {
        challenge_polls: 3,
        ..Default::default()
    });
    open_session(a, MarketCode::Cm).await.unwrap();
    assert!(!d.calls().iter().any(|c| c.starts_with("focus")));
}

#[tokio::test(start_paused = true)]
async fn stops_before_any_request_when_the_check_does_not_pass() {
    let (d, a) = fake(FakeOptions {
        challenge_polls: 1_000_000,
        ..Default::default()
    });
    let start = Instant::now();
    let e = open_session(a, MarketCode::Cm).await.err().unwrap();
    assert_eq!(msg(e), challenge_message(&CARDMARKET_SITE));
    assert_eq!(d.calls().last().unwrap(), "focus 99");
    assert!(!d.calls().iter().any(|c| c.starts_with("remove")));
    assert!(ms(start) >= CHALLENGE_TIMEOUT_MS as u128);
}

#[tokio::test(start_paused = true)]
async fn stops_when_the_opened_window_never_finishes_loading() {
    let (d, a) = fake(FakeOptions {
        load_polls: 1_000_000,
        ..Default::default()
    });
    let start = Instant::now();
    let e = open_session(a, MarketCode::Cm).await.err().unwrap();
    assert!(msg(e).contains("Cardmarket did not load in the tab just opened"));
    assert_eq!(d.calls().last().unwrap(), "focus 99");
    assert!(ms(start) >= LOAD_TIMEOUT_MS as u128);
}

#[tokio::test(start_paused = true)]
async fn says_the_page_did_not_load_when_the_window_cannot_be_scripted() {
    let (d, a) = fake(FakeOptions {
        unscriptable: true,
        ..Default::default()
    });
    let e = open_session(a, MarketCode::Cm).await.err().unwrap();
    assert_eq!(msg(e), not_loaded_message(&CARDMARKET_SITE));
    assert_eq!(d.calls().last().unwrap(), "focus 99");
}

#[tokio::test(start_paused = true)]
async fn stops_at_once_when_the_user_closes_the_window_while_it_loads() {
    let (_d, a) = fake(FakeOptions {
        load_polls: 1_000_000,
        closed_after: Some(2),
        ..Default::default()
    });
    let start = Instant::now();
    let e = open_session(a, MarketCode::Cm).await.err().unwrap();
    assert!(msg(e).contains("Cardmarket tab just opened was closed"));
    assert!(ms(start) < LOAD_TIMEOUT_MS as u128);
}

#[tokio::test(start_paused = true)]
async fn closed_window_gives_closed_message() {
    let (d, a) = fake(FakeOptions::default());
    let s = open_session(a, MarketCode::Cm).await.unwrap();
    let mut agent = s.with_recovery().await.unwrap();
    d.close_window(s.tab);
    // a challenged request on a closed window: the reload finds the window gone
    d.on_call(|_, _| Err(Error::Source(challenged_message("Cardmarket"))));
    let e = agent.call(json!({"cmd": "readStock"})).await.unwrap_err();
    assert_eq!(msg(e), closed_message(&CARDMARKET_SITE));
    // the window is gone: releasing it is not an error
    s.release(Some("whatever")).await;
}

#[tokio::test(start_paused = true)]
async fn pauses_at_a_human_pace_before_the_first_request() {
    let (_d, a) = fake(FakeOptions::default());
    let start = Instant::now();
    open_session(a, MarketCode::Cm).await.unwrap();
    assert!(ms(start) >= READY_PAUSE_MS as u128);
}

#[tokio::test(start_paused = true)]
async fn does_not_fail_when_the_user_already_closed_the_window() {
    let (_d, a) = fake(FakeOptions {
        remove_fails: true,
        ..Default::default()
    });
    let s = open_session(a, MarketCode::Cm).await.unwrap();
    s.release(None).await;
}

#[tokio::test(start_paused = true)]
async fn opens_cardtrader_on_its_own_home() {
    let (d, a) = fake(FakeOptions::default());
    open_session(a, MarketCode::Ct).await.unwrap();
    assert_eq!(d.calls()[0], "create https://www.cardtrader.com/en-EU");
}

// Recovering from Cloudflare's check mid-run.

#[tokio::test(start_paused = true)]
async fn reloads_injects_again_and_repeats_the_request_once() {
    let (d, a) = fake(FakeOptions {
        refresh_challenge_polls: 2,
        ..Default::default()
    });
    let s = open_session(a, MarketCode::Cm).await.unwrap();
    let mut n = 0;
    d.on_call(move |_, req| {
        n += 1;
        if n == 1 {
            Err(Error::Source(challenged_message("Cardmarket")))
        } else {
            Ok(json!({ "echoed": req }))
        }
    });
    let mut agent = s.with_recovery().await.unwrap();
    let out = agent.call(json!({"cmd": "readStock"})).await.unwrap();
    assert_eq!(out, json!({"echoed": {"cmd": "readStock"}}));
    assert_eq!(d.injects().len(), 2);
    assert!(d
        .calls()
        .contains(&"navigate 99 https://www.cardmarket.com/en/Magic".to_string()));
}

#[tokio::test(start_paused = true)]
async fn stops_when_the_request_is_challenged_again_after_the_reload() {
    let (d, a) = fake(FakeOptions::default());
    let s = open_session(a, MarketCode::Cm).await.unwrap();
    d.on_call(|_, _| Err(Error::Source(challenged_message("Cardmarket"))));
    let mut agent = s.with_recovery().await.unwrap();
    let e = agent.call(json!({"cmd": "bulkList"})).await.unwrap_err();
    assert!(msg(e).contains("confirm you're human"));
    assert_eq!(
        d.calls()
            .iter()
            .filter(|c| c.starts_with("navigate"))
            .count(),
        1
    );
}

#[tokio::test(start_paused = true)]
async fn stops_leaving_the_window_in_front_when_the_check_after_the_reload_needs_a_human() {
    let (d, a) = fake(FakeOptions {
        refresh_challenge_polls: 1_000_000,
        ..Default::default()
    });
    let s = open_session(a, MarketCode::Cm).await.unwrap();
    d.on_call(|_, _| Err(Error::Source(challenged_message("Cardmarket"))));
    let mut agent = s.with_recovery().await.unwrap();
    let e = agent.call(json!({"cmd": "readStock"})).await.unwrap_err();
    assert_eq!(msg(e), challenge_message(&CARDMARKET_SITE));
    assert_eq!(d.calls().last().unwrap(), "focus 99");
}

#[tokio::test(start_paused = true)]
async fn never_reloads_for_other_errors() {
    let (d, a) = fake(FakeOptions::default());
    let s = open_session(a, MarketCode::Cm).await.unwrap();
    d.on_call(|_, _| Err(Error::Source("Cardmarket answered 500".into())));
    let mut agent = s.with_recovery().await.unwrap();
    let e = agent.call(json!({"cmd": "readStock"})).await.unwrap_err();
    assert!(msg(e).contains("500"));
    assert!(!d.calls().iter().any(|c| c.starts_with("navigate")));
}

#[tokio::test(start_paused = true)]
async fn agent_sends_requests_and_returns_values() {
    let (d, a) = fake(FakeOptions::default());
    let s = open_session(a, MarketCode::Cm).await.unwrap();
    let agent = s.agent().await.unwrap();
    let v: Value = agent.call(json!({"cmd": "x"})).await.unwrap();
    assert_eq!(v, json!({"cmd": "x"}));
    assert_eq!(d.requests(), [json!({"cmd": "x"})]);
}

fn assert_send<T: Send>(_: T) {}

/// The job runs the session inside `tokio::spawn`: its futures must be `Send` (block_on tests would not notice).
#[tokio::test(start_paused = true)]
async fn session_futures_are_send() {
    let (_d, a) = fake(FakeOptions::default());
    assert_send(open_session(a.clone(), MarketCode::Cm));
    let s = open_session(a, MarketCode::Cm).await.unwrap();
    assert_send(s.refresh());
    assert_send(s.agent());
    let mut agent = s.with_recovery().await.unwrap();
    assert_send(agent.call(json!({})));
    assert_send(s.release(None));
}
