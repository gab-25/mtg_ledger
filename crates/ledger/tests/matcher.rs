use std::collections::HashMap;

use ledger::catalog::cardtrader::Blueprint;
use ledger::catalog::matcher::{match_rows, number_key, MatchResult};
use ledger::catalog::{CardSet, Row};

fn row(id: &str, name: &str, number: &str, set_code: &str, variant: &str, rarity: &str) -> Row {
    Row {
        id: id.into(),
        kind: "card".into(),
        name: name.into(),
        set_code: set_code.into(),
        number: number.into(),
        variant: variant.into(),
        rarity: rarity.into(),
        languages: vec!["en".into()],
        finishes: vec!["nonfoil".into()],
        category: String::new(),
        image_url: String::new(),
        image_large_url: String::new(),
        source_key: String::new(),
        source_cardmarket_id: None,
        price_eur_cents: None,
        price_eur_foil_cents: None,
    }
}

/// A common row of set "a".
fn r(id: &str, name: &str, number: &str) -> Row {
    row(id, name, number, "a", "", "Common")
}

fn bp(id: i64, name: &str, number: &str, code: &str, expansion: &str) -> Blueprint {
    Blueprint {
        id,
        expansion_code: code.into(),
        expansion_name: expansion.into(),
        number: number.into(),
        name: name.into(),
    }
}

/// A blueprint of the expansion "a" (Alpha).
fn a(id: i64, name: &str, number: &str) -> Blueprint {
    bp(id, name, number, "a", "Alpha")
}

fn set(code: &str, name: &str) -> CardSet {
    CardSet {
        code: code.into(),
        name: name.into(),
        released_at: None,
    }
}

fn sets_a() -> Vec<CardSet> {
    vec![set("a", "Alpha")]
}

fn links(pairs: &[(&str, i64)]) -> HashMap<String, i64> {
    pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
}

fn unmatched(pairs: &[(&str, &'static str)]) -> HashMap<String, &'static str> {
    pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
}

fn result(l: &[(&str, i64)], u: &[(&str, &'static str)]) -> MatchResult {
    MatchResult {
        links: links(l),
        unmatched: unmatched(u),
        twins: HashMap::new(),
    }
}

#[test]
fn code_then_name_select_the_expansion() {
    let sets = vec![
        set("a", "Alpha"),
        set("b", "Beta"),
        set("c", "Gamma Set"),
        set("d", "Delta"),
    ];
    let rows = vec![
        row("mtg:a:1", "Card A", "1", "a", "", "Common"),
        row("mtg:b:1", "Card B", "1", "b", "", "Common"),
        row("mtg:c:1", "Card C", "1", "c", "", "Common"),
        row("mtg:d:1", "Card D", "1", "d", "", "Common"),
    ];
    let blueprints = vec![
        bp(1, "Card A", "1", "A", "Something"), // same code, case-insensitive
        bp(2, "Card B", "1", "b", "Beta"),      // same name
        bp(3, "Card B", "1", "ct-b", "Other"),
        bp(4, "Card C", "1", "gs", "Gamma: Set"), // same normalized name
        bp(5, "Card D", "1", "d1", "Delta"),      // two expansions with the name: none
        bp(6, "Card D", "1", "d2", "Delta"),
    ];
    let result = match_rows(&rows, &sets, &blueprints);
    assert_eq!(
        result.links,
        links(&[("mtg:a:1", 1), ("mtg:b:1", 2), ("mtg:c:1", 4)])
    );
    assert_eq!(result.unmatched, unmatched(&[("mtg:d:1", "no expansion")]));
}

#[test]
fn same_name_beats_same_code() {
    // CardTrader's Japanese "Tag Bolt" is "sm9", the English "Team Up" is "teu": a unique expansion of the set's own
    // name wins over a code that names another set.
    let sets = vec![set("sm9", "Team Up")];
    let rows = vec![row("mtg:sm9:11", "Charmander", "11", "sm9", "", "Common")];
    let blueprints = vec![
        bp(1, "Charmander", "11", "sm9", "Tag Bolt"),
        bp(2, "Charmander", "11", "teu", "Team Up"),
    ];
    assert_eq!(
        match_rows(&rows, &sets, &blueprints).links,
        links(&[("mtg:sm9:11", 2)])
    );
}

#[test]
fn number_key_cases() {
    for (value, expected) in [
        ("LOB-EN001", "1"),
        ("OP01-001", "1"),
        ("218/165", "218"),
        ("015", "15"),
        ("R02", "R2"),
        ("SV001", "SV1"),
        ("TG01", "TG1"),
        ("SWSH001", "SWSH1"),
        ("LAVD-ENS23", "S23"),
        ("SS05-ENA09", "A9"),
        ("LON-E062", "62"),
        ("BRC-135", "135"),
        ("P-001", "1"),
    ] {
        assert_eq!(number_key(value), expected, "number_key({value:?})");
    }
}

#[test]
fn unique_number_and_name_links() {
    let rows = vec![row(
        "mtg:a:15",
        "Ariel - On Human Legs",
        "15",
        "a",
        "",
        "Enchanted",
    )];
    let blueprints = vec![
        a(7, "Ariel - On Human Legs - Enchanted", "015"),
        a(8, "Ariel - Spectacular Singer", "016"),
    ];
    assert_eq!(
        match_rows(&rows, &sets_a(), &blueprints),
        result(&[("mtg:a:15", 7)], &[])
    );
}

#[test]
fn name_mismatch_is_not_linked() {
    let rows = vec![
        r("mtg:a:15", "Ariel - On Human Legs", "15"),
        r("mtg:a:16", "Belle", "16"),
        r("mtg:a:17", "", "17"),
    ];
    let blueprints = vec![
        a(7, "Ursula - Deceiver", "015"),
        a(8, "Belle", "016"),
        a(9, "Gaston", "017"),
    ];
    let result = match_rows(&rows, &sets_a(), &blueprints);
    assert_eq!(result.links, links(&[("mtg:a:16", 8)]));
    assert_eq!(
        result.unmatched,
        unmatched(&[("mtg:a:15", "name mismatch"), ("mtg:a:17", "name mismatch")])
    );
}

#[test]
fn row_without_a_blueprint_number_is_not_linked() {
    let rows = vec![r("mtg:a:99", "Belle", "99"), r("mtg:a:x", "Belle", "")];
    let found = match_rows(&rows, &sets_a(), &[a(8, "Belle", "016")]);
    assert_eq!(
        found,
        result(&[], &[("mtg:a:99", "no number"), ("mtg:a:x", "no number")])
    );
}

#[test]
fn base_row_takes_the_blueprint_without_variant_suffix() {
    let sets = vec![set("sfd", "Spiritforged")];
    let rows = vec![
        row("mtg:sfd:R02", "Calm Rune", "R02", "sfd", "", "Common"),
        row(
            "mtg:sfd:R02:altart",
            "Calm Rune",
            "R02",
            "sfd",
            "altart",
            "Showcase",
        ),
    ];
    let blueprints = vec![
        bp(374042, "Calm Rune - SFD", "R02", "sfd", "Spiritforged"),
        bp(
            374043,
            "Calm Rune - SFD | Alternate Art",
            "R02",
            "sfd",
            "Spiritforged",
        ),
    ];
    let found = match_rows(&rows, &sets, &blueprints);
    assert_eq!(
        found.links,
        links(&[("mtg:sfd:R02", 374042), ("mtg:sfd:R02:altart", 374043)])
    );
}

#[test]
fn rarity_words_are_not_a_variant() {
    let sets = vec![set("base2", "Jungle")];
    let rows = vec![row(
        "mtg:base2:14",
        "Articuno",
        "14",
        "base2",
        "",
        "Holo Rare",
    )];
    let blueprints = vec![
        bp(1, "Articuno - Holo Rare | 14/052", "14", "base2", "Jungle"),
        bp(
            2,
            "Articuno - Holo Rare | 14/052 | Reverse Holo",
            "14",
            "base2",
            "Jungle",
        ),
    ];
    assert_eq!(
        match_rows(&rows, &sets, &blueprints).links,
        links(&[("mtg:base2:14", 1)])
    );
}

#[test]
fn variant_words_select_the_blueprint() {
    let sets = vec![set("lob", "Legend of Blue Eyes")];
    let id = "mtg:lob:LOB-EN001:ultra-rare";
    let rows = vec![row(id, "X", "LOB-EN001", "lob", "ultra-rare", "Ultra Rare")];
    let blueprints = vec![
        bp(1, "X - Ultra Rare", "001", "lob", "Legend of Blue Eyes"),
        bp(2, "X - Common", "001", "lob", "Legend of Blue Eyes"),
    ];
    assert_eq!(
        match_rows(&rows, &sets, &blueprints).links,
        links(&[(id, 1)])
    );
}

#[test]
fn variant_row_needs_the_variant_even_on_a_single_blueprint() {
    let rows = vec![
        r("mtg:a:OP01-016", "Nami", "OP01-016"),
        row("mtg:a:OP01-016:p1", "Nami", "OP01-016", "a", "p1", "Common"),
        row("mtg:a:2:foil", "Y", "2", "a", "foil", "Common"),
    ];
    let blueprints = vec![a(1, "Nami", "016"), a(2, "Y - Foil", "2")];
    let found = match_rows(&rows, &sets_a(), &blueprints);
    assert_eq!(
        found.links,
        links(&[("mtg:a:OP01-016", 1), ("mtg:a:2:foil", 2)])
    );
    assert_eq!(
        found.unmatched,
        unmatched(&[("mtg:a:OP01-016:p1", "ambiguous")])
    );
}

#[test]
fn several_candidates_without_one_fit_are_ambiguous() {
    let rows = vec![
        r("mtg:a:1", "X", "1"),
        row("mtg:a:1:foil", "X", "1", "a", "foil", "Common"),
    ];
    let blueprints = vec![a(1, "X - Blue", "1"), a(2, "X - Red", "1")];
    assert_eq!(
        match_rows(&rows, &sets_a(), &blueprints).unmatched,
        unmatched(&[("mtg:a:1", "ambiguous"), ("mtg:a:1:foil", "ambiguous")])
    );
}

#[test]
fn two_rows_on_one_blueprint_link_neither() {
    let rows = vec![
        r("mtg:a:1", "X", "1"),
        r("mtg:a:01", "X", "01"),
        r("mtg:a:2", "Y", "2"),
    ];
    let blueprints = vec![a(1, "X", "1"), a(2, "Y", "2")];
    let found = match_rows(&rows, &sets_a(), &blueprints);
    assert_eq!(found.links, links(&[("mtg:a:2", 2)]));
    assert_eq!(
        found.unmatched,
        unmatched(&[
            ("mtg:a:1", "shared blueprint"),
            ("mtg:a:01", "shared blueprint")
        ])
    );
}

#[test]
fn sealed_rows_are_ignored() {
    let mut sealed = r("mtg:sealed:box", "X", "1");
    sealed.kind = "sealed".into();
    assert_eq!(
        match_rows(&[sealed], &sets_a(), &[a(1, "X", "1")]),
        result(&[], &[])
    );
}

#[test]
fn name_must_end_on_a_word_of_the_blueprint() {
    let rows = vec![
        r("mtg:a:OP01-016", "Nami", "OP01-016"),
        r("mtg:a:17", "Kai\u{2019}Sa", "17"),
    ];
    let blueprints = vec![a(1, "Namiko", "016"), a(2, "Kai'Sa", "17")];
    assert_eq!(
        match_rows(&rows, &sets_a(), &blueprints),
        result(&[("mtg:a:17", 2)], &[("mtg:a:OP01-016", "name mismatch")])
    );
}

fn mtg_sets() -> Vec<CardSet> {
    vec![
        set("snc", "Streets of New Capenna"),
        set("psnc", "Streets of New Capenna Promos"),
    ]
}

const SNC: &str = "Streets of New Capenna";
const PSNC: &str = "Streets of New Capenna Promos";

fn mtg(id: &str, name: &str, number: &str, set_code: &str) -> Row {
    row(id, name, number, set_code, "", "Common")
}

#[test]
fn mtg_number_beyond_the_main_expansion_is_in_its_collectors_or_decks_expansion() {
    // CardTrader puts the showcase/borderless printings of "snc" in "csnc" and the deck cards in "dsnc".
    let rows = vec![
        mtg("mtg:snc:172", "Cabaretti Ascendancy", "172", "snc"),
        mtg("mtg:snc:299", "Cabaretti Ascendancy", "299", "snc"),
        mtg("mtg:snc:450", "Farseek", "450", "snc"),
    ];
    let blueprints = vec![
        bp(1, "Cabaretti Ascendancy", "172", "snc", SNC),
        bp(
            2,
            "Cabaretti Ascendancy - Showcase",
            "299",
            "csnc",
            "Streets of New Capenna Collectors",
        ),
        bp(3, "Farseek", "450", "dsnc", "Streets of New Capenna Decks"),
    ];
    assert_eq!(
        match_rows(&rows, &mtg_sets(), &blueprints),
        result(
            &[("mtg:snc:172", 1), ("mtg:snc:299", 2), ("mtg:snc:450", 3)],
            &[]
        )
    );
}

#[test]
fn mtg_prerelease_and_promo_pack_numbers() {
    // Scryfall's "psnc" holds the prerelease stamped "172s" and the promo pack "172p": CardTrader's "presnc" and
    // "psnc", number without the letter.
    let rows = vec![
        mtg("mtg:psnc:172s", "Cabaretti Ascendancy", "172s", "psnc"),
        mtg("mtg:psnc:172p", "Cabaretti Ascendancy", "172p", "psnc"),
    ];
    let blueprints = vec![
        bp(1, "Cabaretti Ascendancy", "172", "snc", SNC),
        bp(
            2,
            "Cabaretti Ascendancy",
            "172",
            "presnc",
            "Streets of New Capenna Prerelease",
        ),
        bp(3, "Cabaretti Ascendancy", "172", "psnc", PSNC),
    ];
    assert_eq!(
        match_rows(&rows, &mtg_sets(), &blueprints),
        result(&[("mtg:psnc:172s", 2), ("mtg:psnc:172p", 3)], &[])
    );
}

#[test]
fn mtg_lone_candidate_with_treatment_words_links() {
    // A Scryfall collector number is one printing: the treatment CardTrader spells out does not make it ambiguous.
    let rows = vec![
        mtg("mtg:snc:12", "Cloud Key", "12", "snc"),
        mtg("mtg:snc:13", "Mox Jet", "13", "snc"),
    ];
    let blueprints = vec![
        bp(1, "Cloud Key - Retro Frame", "012", "snc", SNC),
        bp(2, "Mox Jet - Retro Frame", "013", "snc", SNC),
        bp(3, "Mox Jet - Retro Frame | Surge Foil", "013", "snc", SNC),
    ];
    assert_eq!(
        match_rows(&rows, &mtg_sets(), &blueprints),
        result(&[("mtg:snc:12", 1)], &[("mtg:snc:13", "ambiguous")])
    );
}

#[test]
fn double_faced_card_matches_on_its_front_face() {
    let rows = vec![mtg(
        "mtg:snc:15",
        "Eye of Ojer Taq // Apex Observatory",
        "15",
        "snc",
    )];
    let blueprints = vec![bp(1, "Eye of Ojer Taq", "015", "snc", SNC)];
    assert_eq!(
        match_rows(&rows, &mtg_sets(), &blueprints).links,
        links(&[("mtg:snc:15", 1)])
    );
}

#[test]
fn mtg_lettered_number_of_the_expansion_itself_goes_first() {
    let rows = vec![mtg("mtg:psnc:2p", "Ajani", "2p", "psnc")];
    let blueprints = vec![
        bp(1, "Ajani", "002", "psnc", PSNC),
        bp(2, "Ajani", "002p", "psnc", PSNC),
    ];
    assert_eq!(
        match_rows(&rows, &mtg_sets(), &blueprints).links,
        links(&[("mtg:psnc:2p", 2)])
    );
}

#[test]
fn mtg_promo_pack_number_does_not_take_the_blueprint_of_its_plain_number() {
    let rows = vec![
        mtg("mtg:psnc:182", "Steel Leaf Champion", "182", "psnc"),
        mtg("mtg:psnc:182p", "Steel Leaf Champion", "182p", "psnc"),
    ];
    let blueprints = vec![bp(1, "Steel Leaf Champion", "182", "psnc", PSNC)];
    assert_eq!(
        match_rows(&rows, &mtg_sets(), &blueprints),
        result(&[("mtg:psnc:182", 1)], &[("mtg:psnc:182p", "no number")])
    );
}

#[test]
fn mtg_foil_only_star_row_is_the_foil_twin_of_its_plain_number() {
    // CardTrader sells a plain foil under the blueprint of the card: Scryfall's foil-only "101★" (or "365z") has none
    // of its own, it shares the one of "101". A "★" row that is not foil-only, or without a "101" row of the same
    // name, is no twin.
    fn foil(id: &str, name: &str, number: &str, finishes: &[&str]) -> Row {
        let mut row = row(id, name, number, "snc", "", "common");
        row.finishes = finishes.iter().map(|f| f.to_string()).collect();
        row
    }
    let rows = vec![
        mtg("mtg:snc:101", "Robe of Mirrors", "101", "snc"),
        foil("mtg:snc:101★", "Robe of Mirrors", "101★", &["foil"]),
        mtg("mtg:snc:365", "Dreadbore", "365", "snc"),
        foil("mtg:snc:365z", "Dreadbore", "365z", &["foil"]),
        mtg("mtg:snc:7", "Sage Owl", "7", "snc"),
        foil("mtg:snc:7★", "Sage Owl", "7★", &["foil", "nonfoil"]),
        foil("mtg:snc:8★", "Scalpelexis", "8★", &["foil"]),
        mtg("mtg:snc:9", "Plains", "9", "snc"),
        foil("mtg:snc:9★", "Island", "9★", &["foil"]),
    ];
    let blueprints = vec![
        bp(1, "Robe of Mirrors", "101", "snc", SNC),
        bp(
            2,
            "Dreadbore - Retro Frame",
            "365",
            "csnc",
            "Streets of New Capenna Collectors",
        ),
    ];
    let found = match_rows(&rows, &mtg_sets(), &blueprints);
    assert_eq!(
        found.links,
        links(&[("mtg:snc:101", 1), ("mtg:snc:365", 2)])
    );
    let twins: HashMap<String, String> = [
        ("mtg:snc:101★", "mtg:snc:101"),
        ("mtg:snc:365z", "mtg:snc:365"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    assert_eq!(found.twins, twins);
    assert_eq!(found.unmatched["mtg:snc:101★"], "foil twin");
    assert_eq!(found.unmatched["mtg:snc:7★"], "no number");
}

#[test]
fn accented_and_ligature_names_match() {
    let rows = vec![
        mtg("mtg:snc:1", "Æther Vial", "1", "snc"),
        mtg("mtg:snc:2", "Jötun Grunt", "2", "snc"),
    ];
    let blueprints = vec![
        bp(1, "Aether Vial", "1", "snc", SNC),
        bp(2, "Jotun Grunt", "2", "snc", SNC),
    ];
    assert_eq!(
        match_rows(&rows, &mtg_sets(), &blueprints).links,
        links(&[("mtg:snc:1", 1), ("mtg:snc:2", 2)])
    );
}
