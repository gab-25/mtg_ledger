//! Money as integer cents (SQLite) and 2-decimal strings (API); percentages rounded half away from zero.

use rust_decimal::{Decimal, RoundingStrategy};

/// Largest amount Django's `DecimalField(max_digits=10, decimal_places=2)` holds, in cents.
const MAX_CENTS: i64 = 9_999_999_999;

/// `1250` -> `"12.50"`.
pub fn to_api(cents: Option<i64>) -> Option<String> {
    cents.map(|c| {
        let sign = if c < 0 { "-" } else { "" };
        let abs = c.unsigned_abs();
        format!("{sign}{}.{:02}", abs / 100, abs % 100)
    })
}

/// Parses `"12"`, `"12.5"` or `"12.50"` into cents. The error is a message for the field.
pub fn parse(s: &str) -> Result<i64, String> {
    let s = s.trim();
    if s.is_empty() {
        return Err("Enter a number.".into());
    }
    if s.contains(',') {
        return Err("Use a dot as the decimal separator.".into());
    }
    if s.starts_with('-') {
        return Err("Ensure this value is greater than or equal to 0.".into());
    }
    let (int, frac) = s.split_once('.').unwrap_or((s, ""));
    let digits = |p: &str| p.bytes().all(|b| b.is_ascii_digit());
    if int.is_empty() || !digits(int) || !digits(frac) || (s.contains('.') && frac.is_empty()) {
        return Err("Enter a number.".into());
    }
    if frac.len() > 2 {
        return Err("Ensure that there are no more than 2 decimal places.".into());
    }
    let too_big = || "Ensure that there are no more than 10 digits in total.".to_string();
    let whole: i64 = int.parse().map_err(|_| too_big())?;
    let frac_cents: i64 = format!("{frac:0<2}").parse().unwrap();
    let cents = whole
        .checked_mul(100)
        .and_then(|w| w.checked_add(frac_cents))
        .filter(|c| *c <= MAX_CENTS)
        .ok_or_else(too_big)?;
    Ok(cents)
}

/// A percentage rounded half away from zero to `places` decimals, never `"-0.0"`.
pub fn percent(value: Decimal, places: u32) -> String {
    let rounded = value.round_dp_with_strategy(places, RoundingStrategy::MidpointAwayFromZero);
    // Adding zero drops a negative zero; the scale of `rounded` may be lower than `places`
    // when the value had fewer decimals, so pad it as Python's quantize does.
    let mut out = rounded + Decimal::ZERO;
    out.rescale(places);
    out.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    #[test]
    fn parses_plain_amounts() {
        assert_eq!(parse("12.5"), Ok(1250));
        assert_eq!(parse("12.50"), Ok(1250));
        assert_eq!(parse("12"), Ok(1200));
        assert_eq!(parse("0.05"), Ok(5));
        assert_eq!(parse(" 3 "), Ok(300));
    }

    #[test]
    fn rejects_bad_amounts() {
        assert!(parse("1,50").is_err());
        assert!(parse("-1").is_err());
        assert!(parse("1.505").is_err());
        assert!(parse("").is_err());
        assert!(parse("abc").is_err());
        assert!(parse("1.").is_err());
        assert!(parse(".5").is_err());
        assert!(parse("100000000").is_err());
        assert!(parse("99999999999999999999").is_err());
        assert_eq!(parse("99999999.99"), Ok(9_999_999_999));
    }

    #[test]
    fn formats_api_amounts() {
        assert_eq!(to_api(Some(1250)), Some("12.50".into()));
        assert_eq!(to_api(Some(5)), Some("0.05".into()));
        assert_eq!(to_api(Some(0)), Some("0.00".into()));
        assert_eq!(to_api(Some(-5)), Some("-0.05".into()));
        assert_eq!(to_api(None), None);
    }

    #[test]
    fn percent_rounds_half_up_without_negative_zero() {
        assert_eq!(percent(dec!(-0.04), 1), "0.0");
        assert_eq!(percent(dec!(12.25), 1), "12.3");
        assert_eq!(percent(dec!(-12.25), 1), "-12.3");
        assert_eq!(percent(dec!(50), 1), "50.0");
        assert_eq!(percent(dec!(50), 0), "50");
        assert_eq!(percent(dec!(0.5), 0), "1");
    }
}
