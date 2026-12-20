//! Turn a recognized glyph string into an exact integer damage value.
//! Values are u128: the display rounds (e.g. "1.23Q"), so the value is the
//! rounded number exactly, and totals cannot overflow at any realistic count.

/// Characters produced by the recognizer: digits, '.', ',', and suffixes
/// k/K M B T Q. Seen in game: "92.4B", "147B", "2,556k", "3,354M".
/// '.' is a decimal point and ',' a thousands separator; a blob the
/// recognizer could not tell apart is passed as '.', and is read as a
/// separator when it is followed by exactly three digits and no suffix.
pub fn parse_damage(s: &str) -> Option<u128> {
    let s = s.trim();
    let last = s.chars().last()?;
    let exp3: u32 = match last {
        'k' | 'K' => 1,
        'M' => 2,
        'B' => 3,
        'T' => 4,
        'Q' => 5,
        _ => 0,
    };
    let body = if exp3 > 0 { &s[..s.len() - 1] } else { s };
    if body.is_empty()
        || !body.starts_with(|c: char| c.is_ascii_digit())
        || body.ends_with(['.', ','])
    {
        return None;
    }
    if body
        .chars()
        .any(|c| !(c.is_ascii_digit() || c == '.' || c == ','))
    {
        return None;
    }
    // Split off the decimal part at the single '.', if any.
    let (int, frac) = match body.matches('.').count() {
        0 => (body, ""),
        1 => body.split_once('.').unwrap(),
        _ => {
            // Several '.': only valid as thousands separators without a suffix ("8.452.120").
            if exp3 != 0 {
                return None;
            }
            (body, "")
        }
    };
    let int_norm = int.replace('.', ",");
    let groups: Vec<&str> = int_norm.split(',').collect();
    if groups[0].is_empty()
        || groups[0].len() > 3 && groups.len() > 1
        || groups[1..].iter().any(|g| g.len() != 3)
    {
        return None;
    }
    let digits: String = groups.concat();
    if exp3 == 0 {
        // No suffix: "8.452" is a separator; a real decimal never appears.
        if !frac.is_empty() {
            if frac.len() != 3 {
                return None;
            }
            return format!("{digits}{frac}").parse().ok();
        }
        return digits.parse().ok();
    }
    if frac.len() > 3 || (groups.len() == 1 && digits.len() > 4) {
        return None;
    }
    let mantissa: u128 = format!("{digits}{frac}").parse().ok()?;
    Some(mantissa * 10u128.pow(3 * exp3) / 10u128.pow(frac.len() as u32))
}

/// Format like the overlay: "#.## M/B/T/Q" (K below a million, plain below 1000).
pub fn format_short(v: f64) -> String {
    // The game itself writes huge hits as thousands of T ("2,035,702T");
    // the meter's own display keeps going: Q(uadrillion), Qi(ntillion),
    // Sx, Sp, then scientific notation.
    if v >= 1e27 {
        return format!("{v:.2e}");
    }
    const UNITS: [(f64, &str); 8] = [
        (1e24, "Sp"),
        (1e21, "Sx"),
        (1e18, "Qi"),
        (1e15, "Q"),
        (1e12, "T"),
        (1e9, "B"),
        (1e6, "M"),
        (1e3, "K"),
    ];
    for (div, u) in UNITS {
        if v >= div {
            return format!("{:.2}{}", v / div, u);
        }
    }
    format!("{:.0}", v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_suffixes() {
        assert_eq!(parse_damage("1.23M"), Some(1_230_000));
        assert_eq!(parse_damage("999K"), Some(999_000));
        assert_eq!(parse_damage("4.5B"), Some(4_500_000_000));
        assert_eq!(parse_damage("12.3T"), Some(12_300_000_000_000));
        assert_eq!(parse_damage("7.891Q"), Some(7_891_000_000_000_000));
        assert_eq!(parse_damage("842"), Some(842));
        assert_eq!(parse_damage("8.452"), Some(8452)); // separator without suffix
        assert_eq!(parse_damage("2,556k"), Some(2_556_000));
        // Above 999T the game seems to keep T with thousands separators.
        assert_eq!(parse_damage("1,234T"), Some(1_234_000_000_000_000));
        assert_eq!(parse_damage("112,542T"), Some(112_542_000_000_000_000));
        // Bugged and extreme hits, and the full-number display mode.
        assert_eq!(parse_damage("2,035,702T"), Some(2_035_702_000_000_000_000));
        assert_eq!(parse_damage("104,676,656"), Some(104_676_656));
        assert_eq!(
            parse_damage("9,223,372,036,854,775,808"),
            Some(9_223_372_036_854_775_808)
        );
        assert_eq!(parse_damage("3,354M"), Some(3_354_000_000));
        assert_eq!(parse_damage("147B"), Some(147_000_000_000));
        assert_eq!(parse_damage("1,234.5M"), Some(1_234_500_000));
    }

    #[test]
    fn rejects_garbage() {
        assert_eq!(parse_damage(""), None);
        assert_eq!(parse_damage("M"), None);
        assert_eq!(parse_damage("1.2.3M"), None);
        assert_eq!(parse_damage("12345M"), None);
        assert_eq!(parse_damage("2,55k"), None);
        assert_eq!(parse_damage(".5M"), None);
        assert_eq!(parse_damage("12.34"), None);
        assert_eq!(parse_damage("1M2"), None);
    }

    #[test]
    fn formats() {
        assert_eq!(format_short(2.035702e18), "2.04Qi");
        assert_eq!(format_short(1.5e28), "1.50e28");
        assert_eq!(format_short(1_234_567.0), "1.23M");
        assert_eq!(format_short(9.87e15), "9.87Q");
        assert_eq!(format_short(2.5e18), "2.50Qi");
        assert_eq!(format_short(512.0), "512");
    }
}
