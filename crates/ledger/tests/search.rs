mod common;

use std::collections::HashMap;

use common::*;
use ledger::search::{search, similarity, suggestion, word_similarity, CatalogFilter};
use ledger::Db;

fn db() -> Db {
    let db = Db::open_in_memory().unwrap();
    seed(&db);
    seed_smart(&db);
    db
}

fn filter(pairs: &[(&str, &str)]) -> CatalogFilter {
    let params: HashMap<String, String> = pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    CatalogFilter::from_query(&params)
}

fn found(db: &Db, q: &str, f: &CatalogFilter) -> Vec<String> {
    let ids = db.with(|c| search(c, q, f)).unwrap();
    names(db, &ids)
}

fn q(db: &Db, q: &str) -> Vec<String> {
    found(db, q, &CatalogFilter::default())
}

#[test]
fn words_in_any_order_and_prefix() {
    let db = db();
    assert_eq!(
        q(&db, "mother rune"),
        ["Mother of Runes", "Mother of Runes Playmat"]
    );
    assert_eq!(
        q(&db, "rune mother"),
        ["Mother of Runes", "Mother of Runes Playmat"]
    );
}

#[test]
fn word_must_start_a_word() {
    assert!(!q(&db(), "mother rune").contains(&"Mother of Prunes".to_owned()));
}

#[test]
fn case_accents_and_punctuation() {
    let db = db();
    assert_eq!(q(&db, "LIM DUL"), ["Lim-Dûl the Necromancer"]);
    assert_eq!(q(&db, "lim-dûl"), ["Lim-Dûl the Necromancer"]);
    assert_eq!(q(&db, "urzas dmr"), ["Urza's Saga"]);
    assert_eq!(q(&db, "Urza's Saga dmr"), ["Urza's Saga"]);
}

#[test]
fn accents_apostrophes_and_ae_are_ignored() {
    let db = Db::open_in_memory().unwrap();
    db.with(|c| {
        expansion(c, "tst", "Test", Some("2024-01-01"));
        for (n, name) in [
            "Jötun Grunt",
            "Urza's Saga",
            "Æther Vial",
            "Delver of Secrets // Insectile Aberration",
        ]
        .iter()
        .enumerate()
        {
            printing(c, "tst", &n.to_string(), name, "card", "");
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(q(&db, "jotun"), ["Jötun Grunt"]);
    assert_eq!(q(&db, "urzas"), ["Urza's Saga"]);
    assert_eq!(q(&db, "aether"), ["Æther Vial"]);
    assert_eq!(q(&db, "Æther"), ["Æther Vial"]);
    assert_eq!(q(&db, "urza's"), ["Urza's Saga"]);
}

#[test]
fn double_faced_card_found_by_back_face() {
    let db = Db::open_in_memory().unwrap();
    db.with(|c| {
        expansion(c, "isd", "Innistrad", Some("2011-09-30"));
        printing(
            c,
            "isd",
            "51",
            "Delver of Secrets // Insectile Aberration",
            "card",
            "",
        );
        Ok(())
    })
    .unwrap();
    assert_eq!(
        q(&db, "insectile"),
        ["Delver of Secrets // Insectile Aberration"]
    );
}

#[test]
fn set_code_in_query() {
    let db = db();
    assert_eq!(q(&db, "mother mh2"), ["Mother of Runes"]);
    assert_eq!(
        q(&db, "DMR"),
        [
            "Counterspell",
            "Lim-Dûl the Necromancer",
            "Mother of Prunes",
            "Queen Mother Ramonda",
            "Urza's Saga",
            "Mother of Runes Playmat"
        ]
    );
}

#[test]
fn search_box_matches_set_code() {
    assert_eq!(
        q(&db(), "MH2"),
        [
            "Endurance",
            "Mother of Runes",
            "Ragavan, Nimble Pilferer",
            "Solitude",
            "Urza’s Saga"
        ]
    );
}

#[test]
fn number_needs_a_set_code() {
    let db = db();
    assert_eq!(q(&db, "dmr 123"), ["Urza's Saga"]);
    assert!(q(&db, "123").is_empty());
}

#[test]
fn number_in_query_ignores_leading_zeros() {
    let db = db();
    assert_eq!(q(&db, "dmr 0123"), ["Urza's Saga"]);
    db.with(|c| {
        printing(c, "dmr", "007", "Seven", "card", "");
        Ok(())
    })
    .unwrap();
    assert_eq!(q(&db, "dmr 7"), ["Seven"]);
}

#[test]
fn number_belongs_to_the_named_set() {
    let db = db();
    db.with(|c| {
        printing(c, "mh2", "1", "Dmr Golem", "card", "");
        Ok(())
    })
    .unwrap();
    assert!(!q(&db, "dmr 1").contains(&"Dmr Golem".to_owned()));
}

#[test]
fn regex_and_like_characters_are_harmless() {
    let db = db();
    assert!(q(&db, "zzz.*(").is_empty());
    assert!(q(&db, "100%_").is_empty());
}

#[test]
fn blank_words_do_not_filter() {
    let db = db();
    let all: i64 = db
        .with(|c| Ok(c.query_row("SELECT COUNT(*) FROM printing", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(q(&db, " -' ").len() as i64, all);
}

#[test]
fn exact_name_first_then_cards_before_sealed() {
    let db = db();
    db.with(|c| {
        printing(c, "mh2", "11", "Mother", "card", "");
        Ok(())
    })
    .unwrap();
    assert_eq!(q(&db, "mother")[0], "Mother");
    // same relevance: the card before the sealed product
    assert_eq!(
        q(&db, "runes"),
        ["Mother of Runes", "Mother of Runes Playmat"]
    );
}

#[test]
fn starts_with_phrase_ranks_before_other_matches() {
    let db = db();
    assert_eq!(
        q(&db, "mother"),
        [
            "Mother of Prunes",
            "Mother of Runes",
            "Mother of Runes Playmat",
            "Queen Mother Ramonda"
        ]
    );
}

#[test]
fn typo_fallback() {
    assert_eq!(q(&db(), "mothr rnes")[0], "Mother of Runes");
}

#[test]
fn fallback_respects_filters() {
    let db = db();
    assert!(!found(&db, "mothr rnes", &filter(&[("set", "dmr")]))
        .contains(&"Mother of Runes".to_owned()));
}

#[test]
fn typo_with_set_code() {
    assert_eq!(q(&db(), "mothr rnes mh2"), ["Mother of Runes"]);
}

#[test]
fn nonsense_finds_nothing() {
    assert!(q(&db(), "zzzxqv").is_empty());
}

#[test]
fn hyphenated_set_code() {
    let db = db();
    db.with(|c| {
        expansion(c, "sld-cvd", "Secret Lair: Cool", Some("2024-01-01"));
        printing(c, "sld-cvd", "1", "Cool Card", "card", "");
        Ok(())
    })
    .unwrap();
    assert_eq!(q(&db, "sld-cvd"), ["Cool Card"]);
    assert_eq!(q(&db, "SLD-CVD cool"), ["Cool Card"]);
}

#[test]
fn exact_name_with_transliterated_letters() {
    let db = db();
    db.with(|c| {
        printing(c, "dmr", "50", "Sœur Weiß", "card", "");
        Ok(())
    })
    .unwrap();
    assert_eq!(q(&db, "Sœur Weiß"), ["Sœur Weiß"]);
}

#[test]
fn typo_falls_back_to_fuzzy() {
    let db = Db::open_in_memory().unwrap();
    db.with(|c| {
        expansion(c, "m10", "Magic 2010", Some("2009-07-17"));
        expansion(c, "tafr", "Art Series", Some("2021-07-23"));
        printing(c, "tafr", "1", "Art Series: Lightning Bolt", "card", "");
        printing(c, "m10", "146", "Lightning Bolt", "card", "");
        Ok(())
    })
    .unwrap();
    assert_eq!(
        q(&db, "lightnig bolt"),
        ["Lightning Bolt", "Art Series: Lightning Bolt"]
    );
}

#[test]
fn word_similarity_matches_pg_trgm() {
    // reference values from the PostgreSQL documentation (F.35, pg_trgm)
    assert_eq!(word_similarity("word", "two words"), 0.8);
    assert_eq!(similarity("word", "two words"), 0.363_636_37);
    assert_eq!(similarity("", "abc"), 0.0);
    assert_eq!(word_similarity("abc", ""), 0.0);
    assert_eq!(similarity("Word", "word"), 1.0);
}

#[test]
fn suggestion_is_the_closest_name() {
    let db = db();
    let s = |q: &str| db.with(|c| suggestion(c, q)).unwrap();
    assert_eq!(s("counterspel").as_deref(), Some("Counterspell"));
    assert_eq!(s("zzzxqv"), None);
    assert_eq!(s("  "), None);
}

#[test]
fn filters_set_number_kind_category_rarity() {
    let db = db();
    assert_eq!(
        found(&db, "", &filter(&[("set", "DMU")])),
        [
            "Dominaria United Draft Booster Box",
            "Dominaria United Playmat",
            "Sheoldred, the Apocalypse"
        ]
    );
    assert_eq!(
        found(&db, "", &filter(&[("set", "mh2"), ("number", "0138")])),
        ["Ragavan, Nimble Pilferer"]
    );
    assert_eq!(found(&db, "", &filter(&[("kind", "sealed")])).len(), 3);
    assert_eq!(
        found(&db, "", &filter(&[("category", "booster_box")])),
        ["Dominaria United Draft Booster Box"]
    );
    assert_eq!(found(&db, "", &filter(&[("kind", "card")])).len(), 12 + 5);
    db.with(|c| {
        printing_with(c, "ltr", "1", "", "Rare One", "card", "", "rare");
        printing_with(c, "ltr", "2", "", "Mythic One", "card", "", "mythic");
        printing_with(c, "ltr", "3", "", "Common One", "card", "", "common");
        Ok(())
    })
    .unwrap();
    assert_eq!(
        found(&db, "", &filter(&[("rarity", "rare, mythic")])),
        ["Mythic One", "Rare One"]
    );
}

#[test]
fn number_filter_ignores_leading_zeros_and_finds_zero() {
    let db = db();
    db.with(|c| {
        printing(c, "ltr", "0042", "Orcish Army", "card", "");
        printing(c, "ltr", "0", "Zero", "card", "");
        Ok(())
    })
    .unwrap();
    assert_eq!(
        found(&db, "", &filter(&[("number", "42")])),
        ["Orcish Army"]
    );
    assert_eq!(
        found(&db, "", &filter(&[("number", "00042")])),
        ["Orcish Army"]
    );
    assert_eq!(found(&db, "", &filter(&[("number", "0")])), ["Zero"]);
    assert_eq!(found(&db, "", &filter(&[("number", "00")])), ["Zero"]);
}

#[test]
fn bad_kind_is_ignored_and_filter_is_empty() {
    let f = filter(&[
        ("kind", "accessory"),
        ("ordering", "bogus"),
        ("year_min", "abc"),
    ]);
    assert_eq!(f.kind, "");
    assert_eq!(f.ordering, "");
    assert_eq!(f.year, (None, None));
    assert!(
        !f.is_empty(),
        "an unreadable column parameter still counts as searching"
    );
    assert!(filter(&[("kind", "accessory")]).is_empty());
}

#[test]
fn year_ranges_and_orderings() {
    let db = db();
    assert_eq!(
        found(&db, "", &filter(&[("year_min", "2023")])).len(),
        2 + 6
    );
    assert_eq!(
        found(
            &db,
            "",
            &filter(&[("year_min", "2021"), ("year_max", "2021")])
        ),
        [
            "Endurance",
            "Mother of Runes",
            "Ragavan, Nimble Pilferer",
            "Solitude",
            "Urza’s Saga"
        ]
    );
    let by_year = found(&db, "", &filter(&[("set", "mh2"), ("ordering", "year")]));
    assert_eq!(by_year.len(), 5);
    let latest = found(&db, "", &filter(&[("kind", "card"), ("ordering", "year")]));
    assert_eq!(latest[0], "Orcish Bowmasters");
    let oldest = found(&db, "", &filter(&[("kind", "card"), ("ordering", "-year")]));
    assert_eq!(oldest[0], "Thoughtseize");
    let desc = found(&db, "", &filter(&[("set", "dmu"), ("ordering", "-name")]));
    assert_eq!(desc[0], "Sheoldred, the Apocalypse");
}

#[test]
fn owned_and_stock_match_nothing_and_sold_is_zero() {
    let db = db();
    assert!(found(&db, "", &filter(&[("owned", "1")])).is_empty());
    assert!(found(&db, "", &filter(&[("stock_min", "0")])).is_empty());
    assert!(found(&db, "", &filter(&[("stock_max", "10")])).is_empty());
    assert!(found(&db, "", &filter(&[("sold_min", "1")])).is_empty());
    assert!(found(&db, "", &filter(&[("sold_max", "-1")])).is_empty());
    assert_eq!(
        found(
            &db,
            "",
            &filter(&[("sold_min", "0"), ("sold_max", "0"), ("set", "dmr")])
        )
        .len(),
        6
    );
    assert_eq!(
        found(&db, "", &filter(&[("set", "dmr"), ("ordering", "stock")])).len(),
        6
    );
    assert_eq!(
        found(&db, "", &filter(&[("set", "dmr"), ("ordering", "-sold")])).len(),
        6
    );
}

#[test]
fn no_criteria_lists_latest_releases() {
    let db = Db::open_in_memory().unwrap();
    seed(&db);
    let got: Vec<(String, String)> = db
        .with(|c| {
            let ids = search(c, "", &CatalogFilter::default())?;
            ids.iter()
                .map(|id| {
                    Ok(c.query_row(
                        "SELECT expansion_code, name FROM printing WHERE id = ?1",
                        [id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )?)
                })
                .collect()
        })
        .unwrap();
    let expected = [
        ("ltr", "Orcish Bowmasters"),
        ("ltr", "The One Ring"),
        ("dmr", "Counterspell"),
        ("dmu", "Dominaria United Draft Booster Box"),
        ("dmu", "Dominaria United Playmat"),
        ("dmu", "Sheoldred, the Apocalypse"),
        ("neo", "Fable of the Mirror-Breaker"),
        ("neo", "Fable of the Mirror-Breaker"),
        ("mh2", "Endurance"),
        ("mh2", "Ragavan, Nimble Pilferer"),
        ("mh2", "Solitude"),
        ("mh2", "Urza’s Saga"),
        ("2xm", "Thoughtseize"),
        ("2xm", "Wrenn and Six"),
    ];
    let expected: Vec<(String, String)> = expected
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
    assert_eq!(got, expected);
}

#[test]
fn huge_query_is_bounded_and_not_an_error() {
    let db = db();
    let q: String = (0..5000).map(|i| format!("w{i} ")).collect();
    assert!(db
        .with(|c| search(c, &q, &CatalogFilter::default()))
        .unwrap()
        .is_empty());
    let same: String = "mother ".repeat(5000);
    assert_eq!(
        q_names(&db, &same),
        [
            "Mother of Prunes",
            "Mother of Runes",
            "Mother of Runes Playmat",
            "Queen Mother Ramonda"
        ]
    );
}

fn q_names(db: &Db, query: &str) -> Vec<String> {
    q(db, query)
}

#[test]
fn page_is_cut_in_sql_with_the_same_order_and_count() {
    let db = Db::open_in_memory().unwrap();
    db.with(|c| {
        expansion(c, "new", "NEW", Some("2026-01-01"));
        for i in 0..120 {
            printing(
                c,
                "new",
                &i.to_string(),
                &format!("Card {i:03}"),
                "card",
                "",
            );
        }
        Ok(())
    })
    .unwrap();
    let f = CatalogFilter::default();
    let all = db.with(|c| search(c, "card", &f)).unwrap();
    for (param, page, expected) in [
        (None, 1, 0..50),
        (Some("3"), 3, 100..120),
        (Some("9"), 3, 100..120),
        (Some("0"), 3, 100..120),
        (Some("x"), 1, 0..50),
    ] {
        let found = db
            .with(|c| ledger::search::search_page(c, "card", &f, param))
            .unwrap();
        assert_eq!((found.count, found.page, found.num_pages), (120, page, 3));
        assert_eq!(found.ids, all[expected]);
    }
}
