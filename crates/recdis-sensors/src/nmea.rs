//! NMEA 0183 / IEC 61162-1 sentences: checksums, building and parsing.

use std::fmt;

/// XOR of every byte between the start character (`$` or `!`) and `*`.
pub fn checksum(body: &str) -> u8 {
    body.bytes().fold(0, |c, b| c ^ b)
}

/// Builds a sentence from its start character, address (talker and type,
/// for example `GPGGA`) and fields, with checksum and CR LF.
pub fn sentence(start: char, address: &str, fields: &[String]) -> String {
    let mut body = String::from(address);
    for f in fields {
        body.push(',');
        body.push_str(f);
    }
    format!("{start}{body}*{:02X}\r\n", checksum(&body))
}

/// A parsed sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sentence {
    /// `$` for parametric sentences, `!` for encapsulated ones (AIS).
    pub start: char,
    /// Talker identifier, for example `GP` or `AI`.
    pub talker: String,
    /// Sentence type, for example `GGA`.
    pub kind: String,
    /// Data fields after the address.
    pub fields: Vec<String>,
}

/// Why a line is not a valid sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    /// No `$` or `!` at the start.
    NoStart,
    /// No `*hh` checksum.
    NoChecksum,
    /// The checksum does not match.
    BadChecksum {
        /// Checksum in the sentence.
        given: u8,
        /// Checksum of the content.
        computed: u8,
    },
    /// The address field is too short.
    BadAddress,
    /// Longer than the 82 characters IEC 61162-1 allows.
    TooLong,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoStart => f.write_str("no $ or ! at the start"),
            Self::NoChecksum => f.write_str("no checksum"),
            Self::BadChecksum { given, computed } => {
                write!(f, "checksum {given:02X}, content gives {computed:02X}")
            }
            Self::BadAddress => f.write_str("bad address field"),
            Self::TooLong => f.write_str("longer than 82 characters"),
        }
    }
}

impl std::error::Error for ParseError {}

/// Parses one sentence (with or without CR LF), checking its checksum.
pub fn parse(line: &str) -> Result<Sentence, ParseError> {
    let line = line.trim_end_matches(['\r', '\n']);
    if line.len() > 82 {
        return Err(ParseError::TooLong);
    }
    let start = line.chars().next().ok_or(ParseError::NoStart)?;
    if start != '$' && start != '!' {
        return Err(ParseError::NoStart);
    }
    let (body, cs) = line[1..].rsplit_once('*').ok_or(ParseError::NoChecksum)?;
    let given = u8::from_str_radix(cs, 16).map_err(|_| ParseError::NoChecksum)?;
    let computed = checksum(body);
    if given != computed {
        return Err(ParseError::BadChecksum { given, computed });
    }
    let mut parts = body.split(',');
    let address = parts.next().unwrap_or_default();
    if address.len() < 5 || !address.is_ascii() {
        return Err(ParseError::BadAddress);
    }
    // Proprietary sentences (P...) have no two-letter talker.
    let split = if address.starts_with('P') { 1 } else { 2 };
    Ok(Sentence {
        start,
        talker: address[..split].to_string(),
        kind: address[split..].to_string(),
        fields: parts.map(str::to_string).collect(),
    })
}

/// Latitude as `ddmm.mmmm` and hemisphere.
pub fn lat_fields(lat: f64) -> [String; 2] {
    let (d, m) = deg_min(lat.abs());
    [
        format!("{d:02}{m:07.4}"),
        if lat < 0.0 { "S" } else { "N" }.into(),
    ]
}

/// Longitude as `dddmm.mmmm` and hemisphere.
pub fn lon_fields(lon: f64) -> [String; 2] {
    let (d, m) = deg_min(lon.abs());
    [
        format!("{d:03}{m:07.4}"),
        if lon < 0.0 { "W" } else { "E" }.into(),
    ]
}

fn deg_min(a: f64) -> (u32, f64) {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let mut d = a.trunc() as u32;
    let mut m = ((a - a.trunc()) * 60.0 * 10_000.0).round() / 10_000.0;
    if m >= 60.0 {
        d += 1;
        m -= 60.0;
    }
    (d, m)
}

/// Reads `ddmm.mmmm` (or `dddmm.mmmm`) and a hemisphere into degrees.
pub fn parse_lat_lon(value: &str, hemisphere: &str) -> Option<f64> {
    let dot = value.find('.').unwrap_or(value.len());
    if dot < 2 {
        return None;
    }
    let deg: f64 = value[..dot - 2].parse().ok()?;
    let min: f64 = value[dot - 2..].parse().ok()?;
    let v = deg + min / 60.0;
    match hemisphere {
        "N" | "E" => Some(v),
        "S" | "W" => Some(-v),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_of_a_known_sentence() {
        // A widely published GGA example.
        let s = "$GPGGA,123519,4807.038,N,01131.000,E,1,08,0.9,545.4,M,46.9,M,,*47";
        let p = parse(s).expect("valid");
        assert_eq!(p.talker, "GP");
        assert_eq!(p.kind, "GGA");
        assert_eq!(p.fields[1], "4807.038");
        assert_eq!(p.fields.len(), 14);
    }

    #[test]
    fn bad_checksum_and_garbage_are_refused() {
        let s = "$GPGGA,123519,4807.038,N,01131.000,E,1,08,0.9,545.4,M,46.9,M,,*48";
        assert!(matches!(parse(s), Err(ParseError::BadChecksum { .. })));
        assert_eq!(parse("GPGGA,1*00"), Err(ParseError::NoStart));
        assert_eq!(parse("$GPGGA,1"), Err(ParseError::NoChecksum));
        assert_eq!(
            parse(&format!("${}*00", "A".repeat(90))),
            Err(ParseError::TooLong)
        );
    }

    #[test]
    fn build_then_parse() {
        let [la, h] = lat_fields(-24.555);
        let [lo, e] = lon_fields(-81.8);
        assert_eq!((la.as_str(), h.as_str()), ("2433.3000", "S"));
        assert_eq!((lo.as_str(), e.as_str()), ("08148.0000", "W"));
        let s = sentence(
            '$',
            "GPGLL",
            &[la.clone(), h.clone(), lo.clone(), e.clone()],
        );
        assert!(s.ends_with("\r\n"));
        let p = parse(&s).expect("valid");
        let lat = parse_lat_lon(&p.fields[0], &p.fields[1]).expect("lat");
        let lon = parse_lat_lon(&p.fields[2], &p.fields[3]).expect("lon");
        assert!((lat + 24.555).abs() < 1e-6 && (lon + 81.8).abs() < 1e-6);
    }
}
