//! The exchange set catalogue, `CATALOG.031` (S-57 Part 3, catalogue
//! directory records).
//!
//! The catalogue lists every file of an exchange set with its implementation
//! (BIN for cells, ASC or TXT for text), its coverage and its CRC.

use std::fmt;

use recdis_model::geometry::BBox;
use recdis_s57::ddf::{self, DdfError, Field, Value};

/// One file of the exchange set.
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogEntry {
    /// Path relative to the exchange set root, with `/` separators
    /// (the file holds `\`).
    pub file: String,
    /// Long file name (LFIL), often empty.
    pub long_name: String,
    /// Volume (VOLM), for example `V01X01`.
    pub volume: String,
    /// Implementation (IMPL): `BIN` for cells, `ASC` or `TXT` for text.
    pub implementation: String,
    /// Coverage of a cell, when given. West is greater than east when the
    /// cell crosses the antimeridian (see [`BBox::split_antimeridian`]).
    pub bbox: Option<BBox>,
    /// CRC-32 of the file (CRCS), when given.
    pub crc: Option<u32>,
}

impl CatalogEntry {
    /// True when the entry is an S-57 cell file (base or update).
    pub fn is_cell(&self) -> bool {
        self.implementation == "BIN"
            && self
                .file
                .rsplit_once('.')
                .is_some_and(|(_, ext)| ext.len() == 3 && ext.bytes().all(|b| b.is_ascii_digit()))
    }
}

/// Why a catalogue could not be read.
#[derive(Debug, Clone, PartialEq)]
pub enum CatalogError {
    /// The ISO 8211 layer failed.
    Iso8211(DdfError),
    /// A record has no CATD field.
    MissingCatd {
        /// Index of the record.
        record: usize,
    },
}

impl fmt::Display for CatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Iso8211(e) => write!(f, "{e}"),
            Self::MissingCatd { record } => {
                write!(f, "catalogue record {record} has no CATD field")
            }
        }
    }
}

impl std::error::Error for CatalogError {}

impl From<DdfError> for CatalogError {
    fn from(e: DdfError) -> Self {
        Self::Iso8211(e)
    }
}

fn text(f: &Field, label: &str) -> String {
    f.get(label)
        .and_then(Value::as_text)
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn real(f: &Field, label: &str) -> Option<f64> {
    match f.get(label)? {
        Value::Real(r) => Some(*r),
        Value::Int(i) => Some(*i as f64),
        Value::Text(t) => t.trim().parse().ok(),
        _ => None,
    }
}

/// Reads a `CATALOG.031` file.
pub fn read_catalog(bytes: &[u8]) -> Result<Vec<CatalogEntry>, CatalogError> {
    let file = ddf::read(bytes)?;
    let mut out = Vec::with_capacity(file.records.len());
    for (i, r) in file.records.iter().enumerate() {
        let catd = r
            .field("CATD")
            .ok_or(CatalogError::MissingCatd { record: i })?;
        let bbox = match (
            real(catd, "SLAT"),
            real(catd, "WLON"),
            real(catd, "NLAT"),
            real(catd, "ELON"),
        ) {
            (Some(s), Some(w), Some(n), Some(e)) => Some(BBox {
                south: s.min(n),
                west: w,
                north: s.max(n),
                east: e,
            }),
            _ => None,
        };
        let crc = u32::from_str_radix(&text(catd, "CRCS"), 16).ok();
        out.push(CatalogEntry {
            file: text(catd, "FILE").replace('\\', "/"),
            long_name: text(catd, "LFIL"),
            volume: text(catd, "VOLM"),
            implementation: text(catd, "IMPL"),
            bbox,
            crc,
        });
    }
    Ok(out)
}

/// CRC-32 (IEEE 802.3, as S-57 and S-63 use for CRCS).
pub fn crc32(bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut t = [0u32; 256];
        let mut i = 0;
        while i < 256 {
            let mut c = i as u32;
            let mut k = 0;
            while k < 8 {
                c = if c & 1 != 0 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
                k += 1;
            }
            t[i] = c;
            i += 1;
        }
        t
    };
    !bytes
        .iter()
        .fold(!0u32, |c, &b| TABLE[usize::from((c as u8) ^ b)] ^ (c >> 8))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn cell_entries_are_bin_with_numeric_extension() {
        let e = |file: &str, implementation: &str| CatalogEntry {
            file: file.into(),
            long_name: String::new(),
            volume: String::new(),
            implementation: implementation.into(),
            bbox: None,
            crc: None,
        };
        assert!(e("US5FL1GA/US5FL1GA.000", "BIN").is_cell());
        assert!(e("US5FL1GA/US5FL1GA.012", "BIN").is_cell());
        assert!(!e("US5FL1GA/US270GAA.TXT", "TXT").is_cell());
        assert!(!e("CATALOG.031", "ASC").is_cell());
    }
}
