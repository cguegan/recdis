//! Position and scale text as mariners read them.

/// Latitude as `24°33.300'N`.
pub fn lat(v: f64) -> String {
    dm(v, 'N', 'S', 2)
}

/// Longitude as `081°48.000'W`.
pub fn lon(v: f64) -> String {
    dm(v, 'E', 'W', 3)
}

fn dm(v: f64, pos: char, neg: char, width: usize) -> String {
    let h = if v < 0.0 { neg } else { pos };
    let a = v.abs();
    let mut deg = a.trunc();
    let mut min = ((a - deg) * 60.0 * 1000.0).round() / 1000.0;
    if min >= 60.0 {
        deg += 1.0;
        min -= 60.0;
    }
    format!("{deg:0width$.0}°{min:06.3}'{h}")
}

/// Scale as `1:20 000`.
pub fn scale(denominator: f64) -> String {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let n = denominator.round() as u64;
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push('\u{202f}');
        }
        out.push(c);
    }
    format!("1:{out}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_in_degrees_and_minutes() {
        assert_eq!(lat(24.555), "24°33.300'N");
        assert_eq!(lon(-81.8), "081°48.000'W");
        assert_eq!(lat(-0.5), "00°30.000'S");
        assert_eq!(lat(59.999_999_9), "60°00.000'N");
    }

    #[test]
    fn scale_with_thin_spaces() {
        assert_eq!(scale(20_000.0), "1:20\u{202f}000");
        assert_eq!(scale(1_500_000.0), "1:1\u{202f}500\u{202f}000");
        assert_eq!(scale(500.0), "1:500");
    }
}
