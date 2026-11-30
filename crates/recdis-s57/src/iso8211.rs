//! ISO/IEC 8211 record leader and directory (the layer S-57 is encoded in).
//!
//! Every input byte is treated as untrusted: all lengths and offsets are
//! checked before use, and parsing never panics.

use core::fmt;

/// Length of an ISO 8211 record leader in bytes.
pub const LEADER_LEN: usize = 24;
/// Field terminator.
pub const FIELD_TERMINATOR: u8 = 0x1e;

/// Kind of record, from leader byte 6.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordKind {
    /// Data Descriptive Record (`L`): describes the fields of the file.
    Descriptive,
    /// Data Record (`D`): leader and directory present.
    Data,
    /// Data Record (`R`): leader and directory repeat the previous record's.
    DataRepeating,
}

/// A parsed record leader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Leader {
    /// Total record length in bytes, leader included.
    pub record_length: usize,
    /// Record kind.
    pub kind: RecordKind,
    /// Length of the field controls at the start of each DDR field (0 in data records).
    pub field_control_length: usize,
    /// Offset of the field area from the start of the record.
    pub field_area_start: usize,
    /// Number of digits used for each field length in the directory.
    pub size_of_length: usize,
    /// Number of digits used for each field position in the directory.
    pub size_of_position: usize,
    /// Number of characters in each field tag.
    pub size_of_tag: usize,
}

/// One directory entry: where a field sits in the field area.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirEntry {
    /// Field tag, for example `DSID` or `FRID`.
    pub tag: String,
    /// Field length in bytes, terminator included.
    pub length: usize,
    /// Field position from the start of the field area.
    pub position: usize,
}

/// Why a record could not be parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Iso8211Error {
    /// Fewer bytes than the leader or the stated record length need.
    Truncated,
    /// A numeric leader or directory value contains non-digits.
    NotANumber {
        /// Byte offset of the bad value within the record.
        offset: usize,
    },
    /// Leader byte 6 is not `L`, `D` or `R`.
    UnknownRecordKind(u8),
    /// A size in the entry map (bytes 20..24) is zero or too large.
    BadEntryMap,
    /// The field area start lies outside the record.
    BadFieldAreaStart,
    /// The directory is not closed by a field terminator.
    UnterminatedDirectory,
    /// A field's position and length fall outside the field area.
    FieldOutOfBounds {
        /// Tag of the offending field.
        tag: String,
    },
}

impl fmt::Display for Iso8211Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated => f.write_str("record is truncated"),
            Self::NotANumber { offset } => write!(f, "expected digits at byte {offset}"),
            Self::UnknownRecordKind(b) => write!(f, "unknown leader identifier 0x{b:02x}"),
            Self::BadEntryMap => f.write_str("invalid entry map in leader"),
            Self::BadFieldAreaStart => f.write_str("field area start outside the record"),
            Self::UnterminatedDirectory => f.write_str("directory has no field terminator"),
            Self::FieldOutOfBounds { tag } => write!(f, "field {tag} lies outside the record"),
        }
    }
}

impl std::error::Error for Iso8211Error {}

fn digits(bytes: &[u8], offset: usize) -> Result<usize, Iso8211Error> {
    if bytes.is_empty() {
        return Err(Iso8211Error::NotANumber { offset });
    }
    let mut n: usize = 0;
    for (i, &b) in bytes.iter().enumerate() {
        if !b.is_ascii_digit() {
            return Err(Iso8211Error::NotANumber { offset: offset + i });
        }
        n = n
            .checked_mul(10)
            .and_then(|n| n.checked_add(usize::from(b - b'0')))
            .ok_or(Iso8211Error::NotANumber { offset })?;
    }
    Ok(n)
}

fn entry_size(b: u8) -> Result<usize, Iso8211Error> {
    match b {
        b'1'..=b'9' => Ok(usize::from(b - b'0')),
        _ => Err(Iso8211Error::BadEntryMap),
    }
}

/// Parses the 24-byte leader at the start of `record`.
pub fn parse_leader(record: &[u8]) -> Result<Leader, Iso8211Error> {
    let l = record.get(..LEADER_LEN).ok_or(Iso8211Error::Truncated)?;
    let record_length = digits(&l[0..5], 0)?;
    let kind = match l[6] {
        b'L' => RecordKind::Descriptive,
        b'D' => RecordKind::Data,
        b'R' => RecordKind::DataRepeating,
        other => return Err(Iso8211Error::UnknownRecordKind(other)),
    };
    let field_control_length = if &l[10..12] == b"  " {
        0
    } else {
        digits(&l[10..12], 10)?
    };
    let field_area_start = digits(&l[12..17], 12)?;
    let size_of_length = entry_size(l[20])?;
    let size_of_position = entry_size(l[21])?;
    let size_of_tag = entry_size(l[23])?;
    if record_length < LEADER_LEN {
        return Err(Iso8211Error::Truncated);
    }
    if field_area_start <= LEADER_LEN || field_area_start > record_length {
        return Err(Iso8211Error::BadFieldAreaStart);
    }
    Ok(Leader {
        record_length,
        kind,
        field_control_length,
        field_area_start,
        size_of_length,
        size_of_position,
        size_of_tag,
    })
}

/// Parses the leader and the directory of one record.
///
/// `record` may hold more bytes than the record; only `record_length` bytes are read.
pub fn parse_header(record: &[u8]) -> Result<(Leader, Vec<DirEntry>), Iso8211Error> {
    let leader = parse_leader(record)?;
    let rec = record
        .get(..leader.record_length)
        .ok_or(Iso8211Error::Truncated)?;
    let dir = &rec[LEADER_LEN..leader.field_area_start];
    let (&last, body) = dir
        .split_last()
        .ok_or(Iso8211Error::UnterminatedDirectory)?;
    if last != FIELD_TERMINATOR {
        return Err(Iso8211Error::UnterminatedDirectory);
    }
    let entry_len = leader.size_of_tag + leader.size_of_length + leader.size_of_position;
    if body.len() % entry_len != 0 {
        return Err(Iso8211Error::UnterminatedDirectory);
    }
    let field_area_len = leader.record_length - leader.field_area_start;
    let mut entries = Vec::with_capacity(body.len() / entry_len);
    for (i, e) in body.chunks_exact(entry_len).enumerate() {
        let base = LEADER_LEN + i * entry_len;
        let (tag, rest) = e.split_at(leader.size_of_tag);
        let (len, pos) = rest.split_at(leader.size_of_length);
        let tag = String::from_utf8_lossy(tag).into_owned();
        let length = digits(len, base + leader.size_of_tag)?;
        let position = digits(pos, base + leader.size_of_tag + leader.size_of_length)?;
        match position.checked_add(length) {
            Some(end) if end <= field_area_len => {}
            _ => return Err(Iso8211Error::FieldOutOfBounds { tag }),
        }
        entries.push(DirEntry {
            tag,
            length,
            position,
        });
    }
    Ok((leader, entries))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a minimal data record with the given fields (tag, body without terminator).
    fn record(fields: &[(&str, &[u8])]) -> Vec<u8> {
        let mut dir = Vec::new();
        let mut area = Vec::new();
        for (tag, body) in fields {
            let len = body.len() + 1;
            dir.extend_from_slice(format!("{tag}{len:03}{:04}", area.len()).as_bytes());
            area.extend_from_slice(body);
            area.push(FIELD_TERMINATOR);
        }
        dir.push(FIELD_TERMINATOR);
        let start = LEADER_LEN + dir.len();
        let total = start + area.len();
        let mut r = format!("{total:05} D     {start:05}   3404").into_bytes();
        assert_eq!(r.len(), LEADER_LEN);
        r.extend(dir);
        r.extend(area);
        r
    }

    #[test]
    fn parses_a_data_record() {
        let r = record(&[("0001", b"\x01\x00"), ("FRID", b"abcdefgh")]);
        let (leader, dir) = parse_header(&r).expect("valid record");
        assert_eq!(leader.kind, RecordKind::Data);
        assert_eq!(leader.record_length, r.len());
        assert_eq!(dir.len(), 2);
        assert_eq!(dir[1].tag, "FRID");
        assert_eq!(dir[1].length, 9);
        assert_eq!(dir[1].position, 3);
    }

    #[test]
    fn rejects_truncated_input() {
        let r = record(&[("FRID", b"abc")]);
        assert_eq!(parse_header(&r[..10]), Err(Iso8211Error::Truncated));
        assert_eq!(
            parse_header(&r[..r.len() - 1]),
            Err(Iso8211Error::Truncated)
        );
    }

    #[test]
    fn rejects_field_outside_record() {
        let mut r = record(&[("FRID", b"abc")]);
        // Directory entry length "004" -> "099".
        r[LEADER_LEN + 4..LEADER_LEN + 7].copy_from_slice(b"099");
        assert!(matches!(
            parse_header(&r),
            Err(Iso8211Error::FieldOutOfBounds { .. })
        ));
    }

    #[test]
    fn rejects_unknown_kind_and_bad_digits() {
        let mut r = record(&[("FRID", b"abc")]);
        r[6] = b'X';
        assert_eq!(parse_leader(&r), Err(Iso8211Error::UnknownRecordKind(b'X')));
        let mut r = record(&[("FRID", b"abc")]);
        r[2] = b'x';
        assert_eq!(
            parse_leader(&r),
            Err(Iso8211Error::NotANumber { offset: 2 })
        );
    }

    #[test]
    fn never_panics_on_short_garbage() {
        for n in 0..64 {
            let junk: Vec<u8> = (0..n).map(|i| (i * 37 % 256) as u8).collect();
            let _ = parse_header(&junk);
        }
    }
}
