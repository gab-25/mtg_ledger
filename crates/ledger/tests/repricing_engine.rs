//! The repricing engine (`repricing::engine`), without the database: port of `ledger/test_repricing.py`.

use ledger::domain::{Market, RuleKind, RuleMarkets, RuleReference};
use ledger::repricing::engine::{
    condition_matches, evaluate, insert_rule, round_price, rule_matches, step_due, Facts, Ratio,
    Refs, Rule,
};
use serde_json::{json, Value};

fn facts() -> Facts {
    Facts {
        market: Market::Cardmarket,
        game: "mtg".into(),
        rarity: "Rare".into(),
        condition: "NM".into(),
        language: "EN".into(),
        foil: false,
        is_product: false,
        set_code: "MH2".into(),
        refs: Refs {
            market: Some(1000),
            cost: None,
            other_market: None,
            current: Some(1000),
        },
        listed_days: Some(3),
        last_step_days: None,
        both_markets: false,
    }
}

fn with_refs(refs: Refs) -> Facts {
    Facts { refs, ..facts() }
}

fn refs(market: Option<i64>, cost: Option<i64>, other: Option<i64>, current: Option<i64>) -> Refs {
    Refs {
        market,
        cost,
        other_market: other,
        current,
    }
}

fn rule(name: &str) -> Rule {
    static NEXT_ID: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(1);
    Rule::new(
        NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        name,
        RuleKind::Price,
    )
}

fn pct(name: &str, hundredths: i64) -> Rule {
    Rule {
        adjust_pct_hundredths: hundredths,
        ..rule(name)
    }
}

fn floor(name: &str, hundredths: i64) -> Rule {
    Rule {
        kind: RuleKind::Floor,
        adjust_pct_hundredths: hundredths,
        ..rule(name)
    }
}

fn cond(field: &str, op: &str, value: Value) -> Value {
    json!({"field": field, "op": op, "value": value})
}

fn name_of(rule: &Option<ledger::repricing::engine::RuleRef>) -> &str {
    &rule.as_ref().unwrap().name
}

// --- ConditionTest -------------------------------------------------------------

#[test]
fn in_fields() {
    let f = Facts {
        game: "pokemon".into(),
        rarity: "Mythic".into(),
        condition: "LP".into(),
        language: "IT".into(),
        set_code: "MH2".into(),
        ..facts()
    };
    assert!(condition_matches(
        &cond("game", "in", json!(["mtg", "pokemon"])),
        &f
    ));
    assert!(!condition_matches(&cond("game", "in", json!(["mtg"])), &f));
    assert!(condition_matches(
        &cond("rarity", "in", json!(["mythic"])),
        &f
    )); // case-insensitive
    assert!(condition_matches(
        &cond("condition", "in", json!(["LP", "PL"])),
        &f
    ));
    assert!(!condition_matches(
        &cond("condition", "in", json!(["NM"])),
        &f
    ));
    assert!(condition_matches(
        &cond("language", "in", json!(["IT"])),
        &f
    ));
    assert!(condition_matches(&cond("set", "in", json!(["mh2"])), &f));
    assert!(!condition_matches(&cond("set", "in", json!(["neo"])), &f));
}

#[test]
fn eq_fields() {
    let f = Facts {
        foil: true,
        is_product: false,
        both_markets: true,
        refs: refs(Some(1000), Some(100), None, Some(1000)),
        ..facts()
    };
    assert!(condition_matches(&cond("foil", "eq", json!(true)), &f));
    assert!(!condition_matches(
        &cond("is_product", "eq", json!(true)),
        &f
    ));
    assert!(condition_matches(
        &cond("both_markets", "eq", json!(true)),
        &f
    ));
    assert!(condition_matches(
        &cond("cost_known", "eq", json!(true)),
        &f
    ));
    assert!(condition_matches(
        &cond("cost_known", "eq", json!(false)),
        &facts()
    ));
}

#[test]
fn market_condition() {
    let f = with_refs(refs(Some(500), None, None, Some(1000)));
    assert!(condition_matches(&cond("market", "gte", json!("5")), &f));
    assert!(!condition_matches(
        &cond("market", "gte", json!("5.01")),
        &f
    ));
    assert!(condition_matches(&cond("market", "lte", json!("5.00")), &f));
    assert!(condition_matches(
        &cond("market", "between", json!(["1", "5"])),
        &f
    ));
    assert!(!condition_matches(
        &cond("market", "between", json!(["6", "9"])),
        &f
    ));
    let none = with_refs(refs(None, None, None, Some(1000)));
    assert!(!condition_matches(
        &cond("market", "lte", json!("100")),
        &none
    ));
}

#[test]
fn market_condition_values_are_exact_decimals_from_strings_or_numbers() {
    let f = with_refs(refs(Some(150), None, None, Some(1000)));
    assert!(condition_matches(&cond("market", "gte", json!("1.50")), &f));
    assert!(condition_matches(&cond("market", "gte", json!(1.5)), &f));
    assert!(condition_matches(&cond("market", "lte", json!(1.5)), &f));
    assert!(!condition_matches(&cond("market", "gte", json!(1.51)), &f));
    assert!(condition_matches(
        &cond("market", "between", json!([1.5, "1.50"])),
        &f
    ));
    let g = with_refs(refs(Some(1), None, None, Some(1000)));
    assert!(condition_matches(&cond("market", "gte", json!("0.01")), &g));
    assert!(!condition_matches(
        &cond("market", "gte", json!("0.011")),
        &g
    )); // exact, no rounding
}

#[test]
fn unparsable_condition_value_does_not_match() {
    let f = facts();
    assert!(!condition_matches(&cond("market", "gte", json!("abc")), &f));
    assert!(!condition_matches(&cond("market", "gte", json!(null)), &f));
    assert!(!condition_matches(&cond("market", "gte", json!(true)), &f));
    assert!(!condition_matches(
        &cond("market", "between", json!(["1", "x"])),
        &f
    ));
    assert!(!condition_matches(
        &cond("market", "between", json!("1")),
        &f
    ));
    assert!(!condition_matches(
        &cond("listed_days", "lte", json!("soon")),
        &f
    ));
}

#[test]
fn listed_days() {
    let days = |d: Option<i64>| Facts {
        listed_days: d,
        ..facts()
    };
    assert!(condition_matches(
        &cond("listed_days", "gte", json!("30")),
        &days(Some(30))
    ));
    assert!(!condition_matches(
        &cond("listed_days", "gte", json!("30")),
        &days(Some(29))
    ));
    assert!(condition_matches(
        &cond("listed_days", "lte", json!("0")),
        &days(None)
    )); // never listed
}

#[test]
fn markets_and_all_conditions() {
    let r = Rule {
        markets: RuleMarkets::CardTrader,
        conditions: vec![cond("foil", "eq", json!(false))],
        ..rule("r")
    };
    assert!(!rule_matches(
        &r,
        &Facts {
            market: Market::Cardmarket,
            ..facts()
        }
    ));
    assert!(rule_matches(
        &r,
        &Facts {
            market: Market::CardTrader,
            ..facts()
        }
    ));
    let r = Rule {
        conditions: vec![
            cond("foil", "eq", json!(false)),
            cond("set", "in", json!(["NEO"])),
        ],
        ..rule("r")
    };
    assert!(!rule_matches(&r, &facts()));
    assert!(rule_matches(&rule("r"), &facts())); // no conditions: any listing
}

// --- EvaluateTest --------------------------------------------------------------

#[test]
fn price_rule() {
    let r = Rule {
        adjust_pct_hundredths: -1000,
        adjust_abs_cents: 20,
        ..rule("r")
    };
    let out = evaluate(&facts(), &[r], 5, false, None, None);
    assert_eq!(out.price, Some(920)); // 10 x 0.9 + 0.2
    assert_eq!(name_of(&out.rule), "r");
}

#[test]
fn references() {
    let f = with_refs(refs(Some(1000), Some(200), Some(700), Some(600)));
    for (reference, expected) in [
        (RuleReference::Market, 1000),
        (RuleReference::Cost, 200),
        (RuleReference::OtherMarket, 700),
        (RuleReference::Current, 600),
    ] {
        let r = Rule {
            reference,
            ..rule("r")
        };
        assert_eq!(
            evaluate(&f, &[r], 5, false, None, None).price,
            Some(expected),
            "{reference:?}"
        );
    }
}

#[test]
fn market_reference() {
    let f = with_refs(refs(Some(1000), None, None, Some(1200)));
    let r = Rule {
        reference: RuleReference::Market,
        adjust_pct_hundredths: -100,
        round_to: Some(1),
        ..rule("r")
    };
    assert_eq!(evaluate(&f, &[r], 5, false, None, None).price, Some(990));
}

#[test]
fn first_price_rule_wins() {
    let a = Rule {
        conditions: vec![cond("set", "in", json!(["NEO"]))],
        ..pct("a", 5000)
    };
    let rules = [a, pct("b", -2000), pct("c", 2000)];
    let out = evaluate(&facts(), &rules, 5, false, None, None);
    assert_eq!((name_of(&out.rule), out.price), ("b", Some(800)));
}

#[test]
fn rule_without_its_reference_is_skipped() {
    let cost = Rule {
        reference: RuleReference::Cost,
        ..rule("cost")
    };
    let rules = [cost, rule("market")]; // the default reference: market
    assert_eq!(
        name_of(&evaluate(&facts(), &rules, 5, false, None, None).rule),
        "market"
    );
    let no_market = with_refs(refs(None, None, None, Some(1000)));
    assert!(
        evaluate(&no_market, &[rule("market")], 5, false, None, None)
            .rule
            .is_none()
    );
}

#[test]
fn inactive_rules_are_skipped() {
    let off = Rule {
        adjust_pct_hundredths: 5000,
        active: false,
        ..rule("off")
    };
    let rules = [off, rule("on")];
    assert_eq!(
        name_of(&evaluate(&facts(), &rules, 5, false, None, None).rule),
        "on"
    );
}

#[test]
fn floors_after_the_price_rule() {
    let rules = [
        floor("floor", -2000), // before it: floors apply after
        pct("cheap", -5000),
        floor("floor2", -1900), // 8.10 over 8.00
    ];
    let out = evaluate(&facts(), &rules, 5, false, None, None);
    assert_eq!(out.price, Some(810));
    assert_eq!(name_of(&out.rule), "cheap");
    assert_eq!(name_of(&out.floor_rule), "floor2");
    assert!(out.blocked_by_floor);
}

#[test]
fn floor_without_price_rule() {
    let f = with_refs(refs(Some(1000), None, None, Some(300)));
    let out = evaluate(&f, &[floor("f", -2000)], 5, false, None, None);
    assert_eq!(out.price, Some(800));
    assert!(out.rule.is_none());
    assert_eq!(name_of(&out.floor_rule), "f");
}

#[test]
fn no_rule_leaves_the_price_exactly() {
    let f = with_refs(refs(Some(1000), None, None, Some(333)));
    let out = evaluate(&f, &[], 5, false, None, None);
    assert_eq!(out.price, Some(333)); // not re-rounded to 3.35
    assert_eq!(out.moved(Some(333)), None);
}

#[test]
fn hold_below_cost() {
    let f = with_refs(refs(Some(1000), Some(903), None, Some(1000)));
    let out = evaluate(&f, &[pct("r", -5000)], 5, true, None, None);
    assert_eq!(out.price, Some(905)); // cost 9.03 rounded up, never under it
    assert!(out.held_at_cost && out.blocked_by_floor);
    assert_eq!(
        evaluate(&f, &[pct("r", -5000)], 5, false, None, None).price,
        Some(500)
    ); // setting off
}

#[test]
fn market_minimum() {
    let r = Rule {
        round_to: Some(1),
        ..rule("r")
    };
    let f = with_refs(refs(Some(1), None, None, Some(100)));
    assert_eq!(
        evaluate(&f, std::slice::from_ref(&r), 5, false, None, None).price,
        Some(2)
    ); // Cardmarket
    let ct = Facts {
        market: Market::CardTrader,
        ..f.clone()
    };
    assert_eq!(
        evaluate(&ct, std::slice::from_ref(&r), 5, false, None, None).price,
        Some(1)
    );
    assert!(!evaluate(&f, &[r], 5, false, None, None).blocked_by_floor);
}

#[test]
fn rounding() {
    let f = with_refs(refs(Some(100), None, None, Some(1000)));
    let price = |pct_h: i64, step: i64, round_to: Option<i64>| {
        let r = Rule {
            round_to,
            ..pct("r", pct_h)
        };
        evaluate(&f, &[r], step, false, None, None).price
    };
    assert_eq!(price(1200, 5, None), Some(110)); // default step 0.05
    assert_eq!(price(1300, 5, None), Some(115));
    assert_eq!(price(1300, 50, None), Some(100));
    assert_eq!(price(1300, 5, Some(1)), Some(113));
    assert_eq!(price(1300, 5, Some(100)), Some(100));
}

#[test]
fn round_price_function() {
    assert_eq!(round_price(Ratio::new(2997, 10), 5, None), 300); // 2.997
    let m = Some(Ratio::cents(201));
    assert_eq!(round_price(Ratio::cents(201), 5, m), 205);
    assert_eq!(round_price(Ratio::cents(2), 5, Some(Ratio::cents(2))), 5);
    assert_eq!(round_price(Ratio::cents(1), 2, None), 2); // half up
}

#[test]
fn candidate_skips_price_rules() {
    let rules = [pct("r", 5000), floor("f", -2000)];
    assert_eq!(
        evaluate(&facts(), &rules, 5, false, Some(Ratio::cents(1200)), None).price,
        Some(1200)
    );
    assert_eq!(
        evaluate(&facts(), &rules, 5, false, Some(Ratio::cents(500)), None).price,
        Some(800)
    ); // floor
}

#[test]
fn fallback_for_a_new_listing() {
    let f = with_refs(refs(Some(1000), None, None, None));
    assert_eq!(
        evaluate(&f, &[], 5, false, None, Some(402)).price,
        Some(400)
    );
    assert_eq!(evaluate(&f, &[], 5, false, None, None).price, None);
    let cur = Rule {
        reference: RuleReference::Current,
        ..rule("cur")
    };
    let rules = [cur, pct("t", 1000)];
    assert_eq!(
        name_of(&evaluate(&f, &rules, 5, false, None, None).rule),
        "t"
    );
}

#[test]
fn no_rule_prices_unpriced_listing_at_market() {
    let f = with_refs(refs(Some(400), None, None, None));
    let out = evaluate(&f, &[], 5, false, None, f.refs.market);
    assert_eq!(out.price, Some(400));
    assert!(out.rule.is_none());
    assert_eq!(out.moved(None), Some(400));
}

#[test]
fn no_rule_keeps_current_price() {
    let f = with_refs(refs(Some(400), None, None, Some(700)));
    let out = evaluate(&f, &[], 5, false, None, f.refs.market);
    assert_eq!(out.price, Some(700));
    assert_eq!(out.moved(Some(700)), None);
}

#[test]
fn moved_ignores_less_than_a_cent() {
    let out = evaluate(&facts(), &[pct("r", 0)], 5, false, None, None);
    assert_eq!(out.moved(Some(1000)), None);
    assert_eq!(out.moved(Some(999)), Some(1000));
}

#[test]
fn pct_adjustment_is_exact_like_decimal() {
    // 0.07 x (1 - 33.33%) = 0.046669: step 0.01 -> 0.05, step 0.05 -> 0.05; 0.02 minimum is lower
    let f = with_refs(refs(Some(7), None, None, Some(7)));
    let r = |round_to| Rule {
        round_to: Some(round_to),
        ..pct("r", -3333)
    };
    assert_eq!(evaluate(&f, &[r(1)], 5, false, None, None).price, Some(5));
    assert_eq!(evaluate(&f, &[r(5)], 5, false, None, None).price, Some(5));
    // an exact half rounds up: 0.25 x 1.10 = 0.275 -> 0.28 (a float would give 0.27)
    let g = with_refs(refs(Some(25), None, None, Some(25)));
    let r = Rule {
        round_to: Some(1),
        ..pct("r", 1000)
    };
    assert_eq!(evaluate(&g, &[r], 5, false, None, None).price, Some(28));
    // 1.005 as 100.5 cents
    let h = with_refs(refs(Some(201), None, None, Some(201)));
    let r = Rule {
        round_to: Some(1),
        ..pct("r", -5000)
    };
    assert_eq!(evaluate(&h, &[r], 5, false, None, None).price, Some(101));
}

#[test]
fn floor_rounds_up_to_the_step_not_to_the_nearest() {
    // price 10.00, floor 10.20 binding, step 1.00: nearest would be 10.00, the floor makes it 11.00
    let f = with_refs(refs(Some(1020), None, None, Some(1000)));
    let p = Rule {
        reference: RuleReference::Current,
        round_to: Some(100),
        ..rule("p")
    };
    let fl = Rule {
        kind: RuleKind::Floor,
        ..rule("f")
    }; // reference market: 10.20
    let out = evaluate(&f, &[p, fl], 5, false, None, None);
    assert!(out.blocked_by_floor);
    assert_eq!(out.price, Some(1100));
}

#[test]
fn a_huge_scale_condition_value_does_not_overflow() {
    let f = with_refs(refs(Some(9_999_999_999), None, None, Some(1000)));
    let tiny = "0.0000000000000000000000000001";
    assert!(!condition_matches(&cond("market", "gte", json!(tiny)), &f));
    assert!(!condition_matches(&cond("market", "lte", json!(tiny)), &f));
    assert!(!condition_matches(
        &cond("market", "between", json!([tiny, "1"])),
        &f
    ));
}

#[test]
fn market_reference_without_market_price_skips_the_rule() {
    let f = with_refs(refs(None, None, None, Some(777)));
    let out = evaluate(&f, &[pct("r", -1000)], 5, false, None, None);
    assert!(out.rule.is_none());
    assert_eq!(out.price, Some(777)); // neither 0 nor gone, not re-rounded
}

// --- OverTimeTest --------------------------------------------------------------

fn over() -> Rule {
    Rule {
        kind: RuleKind::OverTime,
        interval_days: Some(7),
        ..pct("drop", -1000)
    }
}

#[test]
fn step_when_due() {
    let f = Facts {
        listed_days: Some(7),
        ..with_refs(refs(Some(1000), None, None, Some(1000)))
    };
    let out = evaluate(&f, &[over()], 5, false, None, None);
    assert_eq!(
        (out.price, out.stepped, name_of(&out.rule)),
        (Some(900), true, "drop")
    );
}

#[test]
fn no_step_before_the_interval() {
    let f = Facts {
        listed_days: Some(6),
        ..with_refs(refs(Some(1000), None, None, Some(1000)))
    };
    let out = evaluate(&f, &[over(), rule("later")], 5, false, None, None);
    assert_eq!(
        (out.price, out.stepped, name_of(&out.rule)),
        (Some(1000), false, "drop")
    ); // it still wins
}

#[test]
fn next_step_after_the_last() {
    let r = over();
    let f = |listed, last| Facts {
        listed_days: listed,
        last_step_days: last,
        ..facts()
    };
    assert!(!step_due(&r, &f(Some(30), Some(3))));
    assert!(step_due(&r, &f(Some(30), Some(7))));
    assert!(step_due(&r, &f(Some(30), None)));
    assert!(!step_due(&r, &f(None, None))); // never published
}

#[test]
fn steps_stop_at_a_floor() {
    let f = Facts {
        listed_days: Some(10),
        ..with_refs(refs(Some(1000), None, None, Some(850)))
    };
    let out = evaluate(&f, &[over(), floor("f", -2000)], 5, false, None, None);
    assert_eq!(out.price, Some(800));
    assert_eq!(name_of(&out.floor_rule), "f");
}

// --- InsertRuleTest ------------------------------------------------------------

fn named(rules: &[Rule]) -> Vec<&str> {
    rules.iter().map(|r| r.name.as_str()).collect()
}

#[test]
fn insert_and_replace() {
    let mk = |name: &str, id: i64| Rule::new(id, name, RuleKind::Price);
    let (a, b, c, new) = (mk("a", 1), mk("b", 2), mk("c", 3), mk("n", 4));
    let all = vec![a, b, c];
    assert_eq!(
        named(&insert_rule(&all, new.clone(), None, None)),
        ["a", "b", "c", "n"]
    );
    assert_eq!(
        named(&insert_rule(&all, new.clone(), Some(1), None)),
        ["n", "a", "b", "c"]
    );
    assert_eq!(
        named(&insert_rule(&all, new, Some(2), Some(3))),
        ["a", "n", "b"]
    );
}
