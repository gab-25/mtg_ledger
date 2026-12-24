//! Plan items and changes for the sync tests (the extension's `test/helpers.ts`).

use std::sync::atomic::{AtomicI64, Ordering};

use ledger::sync::types::{PlanAction, PlanChange, PlanItem};

static NEXT_ID: AtomicI64 = AtomicI64::new(1);

fn next_id() -> i64 {
    NEXT_ID.fetch_add(1, Ordering::SeqCst)
}

/// A Magic card item (Ragavan), changed by `f`.
pub fn item(f: impl FnOnce(&mut PlanItem)) -> PlanItem {
    let mut item = PlanItem {
        id: next_id(),
        name: "Ragavan, Nimble Pilferer".into(),
        printing_id: "mtg:mh2:138".into(),
        set_code: "mh2".into(),
        set_name: "Modern Horizons 2".into(),
        cm_expansion_name: None,
        collector_number: "138".into(),
        variant: String::new(),
        rarity: "Mythic".into(),
        cm_product_id: Some(576041),
        ct_blueprint_id: None,
        game: "mtg".into(),
        condition: "NM".into(),
        language: "EN".into(),
        foil: false,
        kind: "card".into(),
    };
    f(&mut item);
    item
}

/// A create of one copy at 10.00, changed by `f`.
pub fn change(f: impl FnOnce(&mut PlanChange)) -> PlanChange {
    let mut change = PlanChange {
        listing_id: next_id(),
        action: PlanAction::Create,
        market_listing_id: String::new(),
        quantity: 1,
        price: "10.00".into(),
        comment: String::new(),
        item: item(|_| {}),
    };
    f(&mut change);
    change
}
