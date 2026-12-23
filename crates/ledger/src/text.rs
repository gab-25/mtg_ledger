//! Text folding for search and matching, and collector number canonicalisation.

use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

/// Lower case, accents removed. Letters NFKD does not decompose are mapped the way PostgreSQL `unaccent` does.
fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.nfkd().filter(|c| !is_combining_mark(*c)) {
        for l in c.to_lowercase() {
            match l {
                'æ' => out.push_str("ae"),
                'œ' => out.push_str("oe"),
                'ø' => out.push('o'),
                'đ' | 'ð' => out.push('d'),
                'ł' => out.push('l'),
                'ß' => out.push_str("ss"),
                'þ' => out.push_str("th"),
                'ħ' => out.push('h'),
                'ı' => out.push('i'),
                _ => out.push(l),
            }
        }
    }
    out
}

fn split_alnum(s: &str) -> impl Iterator<Item = String> + '_ {
    s.split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit()))
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
}

/// Lower case, no accents, no apostrophes, every other run of non-alphanumerics one space, trimmed.
pub fn search_text(s: &str) -> String {
    let folded: String = fold(s)
        .chars()
        .filter(|c| !matches!(c, '\'' | '’'))
        .collect();
    split_alnum(&folded).collect::<Vec<_>>().join(" ")
}

/// Canonical collector number: no spaces, no leading zeros, upper case ("012a" -> "12A").
pub fn normalize_number(s: &str) -> String {
    let v: String = s.trim().replace(' ', "").to_uppercase();
    let digits = v.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return v;
    }
    let (num, rest) = v.split_at(digits);
    let num = num.trim_start_matches('0');
    format!("{}{}", if num.is_empty() { "0" } else { num }, rest)
}

/// `normalize_number` without leading zeros, keeping one when the number is all zeros.
pub fn number_key(s: &str) -> String {
    let n = normalize_number(s);
    let stripped = n.trim_start_matches('0');
    if stripped.is_empty() && !n.is_empty() {
        "0".to_owned()
    } else {
        stripped.to_owned()
    }
}

/// ASCII lower case letters and digits only: "Kai’Sa, Evolutionary" -> "kaisaevolutionary".
pub fn norm(s: &str) -> String {
    fold(s)
        .chars()
        .filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        .collect()
}

/// Lower case ASCII words of a name: "Fire // Ice" -> ["fire", "ice"].
pub fn words(s: &str) -> Vec<String> {
    let folded: String = fold(s).chars().filter(char::is_ascii).collect();
    split_alnum(&folded).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_text_folds_names() {
        assert_eq!(search_text("Jötun Grunt"), "jotun grunt");
        assert_eq!(search_text("Urza's Saga"), "urzas saga");
        assert_eq!(search_text("Æther Vial"), "aether vial");
        assert_eq!(
            search_text("Delver of Secrets // Insectile Aberration"),
            "delver of secrets insectile aberration"
        );
        assert_eq!(search_text("  Kai’Sa, Evolutionary "), "kaisa evolutionary");
    }

    #[test]
    fn search_text_maps_like_unaccent() {
        assert_eq!(search_text("Ørn"), "orn");
        assert_eq!(search_text("Straße"), "strasse");
        assert_eq!(search_text("Cœur"), "coeur");
        assert_eq!(search_text("Đ Ł"), "d l");
        assert_eq!(search_text(""), "");
    }

    #[test]
    fn numbers() {
        assert_eq!(normalize_number("012a"), "12A");
        assert_eq!(normalize_number(" 0 "), "0");
        assert_eq!(normalize_number("00"), "0");
        assert_eq!(normalize_number("A1"), "A1");
        assert_eq!(number_key("012a"), "12A");
        assert_eq!(number_key("0A"), "A");
        assert_eq!(number_key("00"), "0");
        assert_eq!(number_key(""), "");
    }

    #[test]
    fn norm_and_words() {
        assert_eq!(norm("Kai’Sa, Evolutionary"), "kaisaevolutionary");
        assert_eq!(words("Fire // Ice"), vec!["fire", "ice"]);
        assert_eq!(words("Æther Vial"), vec!["aether", "vial"]);
        assert_eq!(words("Kai’Sa Urza's"), vec!["kaisa", "urza", "s"]);
    }
}
