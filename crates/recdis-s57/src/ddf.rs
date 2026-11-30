//! ISO/IEC 8211 data descriptive file: field definitions from the DDR, and
//! decoding of data record fields into typed subfield values.
//!
//! Every byte is untrusted. Parsing returns an error instead of panicking,
//! and all lengths are checked before use.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use crate::iso8211::{self, FIELD_TERMINATOR, Iso8211Error, RecordKind};

/// Unit terminator: ends a variable-length subfield.
pub const UNIT_TERMINATOR: u8 = 0x1f;

/// How a subfield is encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubfieldKind {
    /// Character data (`A`).
    Char,
    /// Integer as text (`I`).
    IntText,
    /// Real number as text (`R`).
    RealText,
    /// Bit string (`B(n)`), stored as bytes.
    Bits,
    /// Little-endian unsigned binary integer (`b1n`).
    UnsignedBinary,
    /// Little-endian signed binary integer (`b2n`).
    SignedBinary,
    /// Little-endian IEEE floating point (`b4n`).
    FloatBinary,
}

/// Format of one subfield: its kind and, if fixed, its width in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubfieldFormat {
    /// Encoding of the subfield.
    pub kind: SubfieldKind,
    /// Width in bytes, or `None` for a variable-length subfield ended by a unit terminator.
    pub width: Option<usize>,
}

/// A decoded subfield value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// Empty text, or a numeric text subfield with no digits.
    Empty,
    /// Text (lexical level 0 or 1 decoded as ISO 8859-1, level 2 as UCS-2).
    Text(String),
    /// Integer.
    Int(i64),
    /// Real number.
    Real(f64),
    /// Raw bytes of a bit string.
    Bytes(Vec<u8>),
}

impl Value {
    /// The value as an integer, if it is one.
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Value::Int(i) => Some(*i),
            _ => None,
        }
    }

    /// The value as a real number (integers are converted).
    pub fn as_real(&self) -> Option<f64> {
        match self {
            Value::Real(r) => Some(*r),
            Value::Int(i) => Some(*i as f64),
            _ => None,
        }
    }

    /// The value as text. Numbers are not converted.
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Value::Text(t) => Some(t),
            Value::Empty => Some(""),
            _ => None,
        }
    }

    /// The raw bytes of a bit string.
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Value::Bytes(b) => Some(b),
            _ => None,
        }
    }
}

/// Definition of one field, from the Data Descriptive Record.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldDef {
    /// Field tag, for example `FRID`.
    pub tag: String,
    /// Human-readable field name.
    pub name: String,
    /// Labels of subfields read once, before any repeating group.
    pub fixed_labels: Vec<String>,
    /// Labels of the repeating group (empty if the field does not repeat).
    pub repeat_labels: Vec<String>,
    /// Formats, one per label, fixed labels first.
    pub formats: Vec<SubfieldFormat>,
    /// Lexical level: 0 ASCII, 1 ISO 8859-1, 2 UCS-2.
    pub lexical_level: u8,
}

impl FieldDef {
    /// True when the field has a repeating group.
    pub fn repeats(&self) -> bool {
        !self.repeat_labels.is_empty()
    }

    /// Index of a fixed label.
    pub fn fixed_index(&self, label: &str) -> Option<usize> {
        self.fixed_labels.iter().position(|l| l == label)
    }

    /// Index of a label within the repeating group.
    pub fn repeat_index(&self, label: &str) -> Option<usize> {
        self.repeat_labels.iter().position(|l| l == label)
    }
}

/// A decoded field of a data record.
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    /// The field's definition.
    pub def: Arc<FieldDef>,
    /// Values of the fixed subfields.
    pub values: Vec<Value>,
    /// Values of each repetition of the repeating group.
    pub groups: Vec<Vec<Value>>,
}

impl Field {
    /// Field tag.
    pub fn tag(&self) -> &str {
        &self.def.tag
    }

    /// A fixed subfield by label.
    pub fn get(&self, label: &str) -> Option<&Value> {
        self.def.fixed_index(label).and_then(|i| self.values.get(i))
    }

    /// One subfield of a repeating group by label.
    pub fn group_get<'a>(&self, group: &'a [Value], label: &str) -> Option<&'a Value> {
        self.def.repeat_index(label).and_then(|i| group.get(i))
    }
}

/// One data record: its fields in file order.
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    /// Fields of the record, the record identifier field (`0001`) included.
    pub fields: Vec<Field>,
}

impl Record {
    /// The first field with this tag.
    pub fn field(&self, tag: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.tag() == tag)
    }

    /// All fields with this tag, in order.
    pub fn fields_with<'a>(&'a self, tag: &'a str) -> impl Iterator<Item = &'a Field> + 'a {
        self.fields.iter().filter(move |f| f.tag() == tag)
    }
}

/// Why a data descriptive file could not be read.
#[derive(Debug, Clone, PartialEq)]
pub enum DdfError {
    /// Error in a record leader or directory.
    Record {
        /// Byte offset of the record in the file.
        offset: usize,
        /// The underlying error.
        error: Iso8211Error,
    },
    /// The first record is not a Data Descriptive Record.
    NoDescriptiveRecord,
    /// A field description in the DDR is malformed.
    BadFieldDef {
        /// Field tag.
        tag: String,
        /// What is wrong.
        reason: &'static str,
    },
    /// A data record uses a tag the DDR does not define.
    UndefinedField(String),
    /// A field's bytes do not match its definition.
    BadField {
        /// Field tag.
        tag: String,
        /// Byte offset of the record in the file.
        offset: usize,
        /// What is wrong.
        reason: &'static str,
    },
}

impl fmt::Display for DdfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Record { offset, error } => write!(f, "record at byte {offset}: {error}"),
            Self::NoDescriptiveRecord => f.write_str("file does not start with a DDR"),
            Self::BadFieldDef { tag, reason } => write!(f, "field definition {tag}: {reason}"),
            Self::UndefinedField(tag) => write!(f, "field {tag} is not defined in the DDR"),
            Self::BadField {
                tag,
                offset,
                reason,
            } => write!(f, "field {tag} in record at byte {offset}: {reason}"),
        }
    }
}

impl std::error::Error for DdfError {}

/// A whole ISO 8211 file: field definitions and data records.
#[derive(Debug, Clone, PartialEq)]
pub struct DataFile {
    /// Field definitions by tag.
    pub defs: HashMap<String, Arc<FieldDef>>,
    /// Data records in file order.
    pub records: Vec<Record>,
}

/// Reads a whole ISO 8211 file.
pub fn read(bytes: &[u8]) -> Result<DataFile, DdfError> {
    let mut reader = Reader::new(bytes)?;
    let mut records = Vec::new();
    while let Some(r) = reader.next_record()? {
        records.push(r);
    }
    Ok(DataFile {
        defs: reader.defs,
        records,
    })
}

/// Reads data records one at a time, so a caller can adjust field
/// definitions (for example the lexical level) after the first records.
#[derive(Debug)]
pub struct Reader<'a> {
    bytes: &'a [u8],
    offset: usize,
    defs: HashMap<String, Arc<FieldDef>>,
}

impl<'a> Reader<'a> {
    /// Parses the Data Descriptive Record and positions on the first data record.
    pub fn new(bytes: &'a [u8]) -> Result<Self, DdfError> {
        let (offset, defs) = read_ddr(bytes)?;
        Ok(Self {
            bytes,
            offset,
            defs,
        })
    }

    /// Field definitions read from the DDR.
    pub fn defs(&self) -> &HashMap<String, Arc<FieldDef>> {
        &self.defs
    }

    /// Overrides the lexical level of one field for the records still to be read.
    pub fn set_lexical_level(&mut self, tag: &str, level: u8) {
        if let Some(def) = self.defs.get_mut(tag) {
            Arc::make_mut(def).lexical_level = level;
        }
    }

    /// Reads the next data record, or `None` at the end of the file.
    pub fn next_record(&mut self) -> Result<Option<Record>, DdfError> {
        let offset = self.offset;
        let Some(rec) = self.bytes.get(offset..) else {
            return Ok(None);
        };
        // Some producers pad the end of a file; stop at trailing padding.
        if rec.iter().all(|&b| b == 0 || b == b' ') {
            self.offset = self.bytes.len();
            return Ok(None);
        }
        let (leader, dir) =
            iso8211::parse_header(rec).map_err(|error| DdfError::Record { offset, error })?;
        if leader.kind != RecordKind::Data {
            return Err(DdfError::Record {
                offset,
                error: Iso8211Error::UnknownRecordKind(rec[6]),
            });
        }
        let area = &rec[leader.field_area_start..leader.record_length];
        let mut fields = Vec::with_capacity(dir.len());
        for entry in &dir {
            let def = self
                .defs
                .get(&entry.tag)
                .ok_or_else(|| DdfError::UndefinedField(entry.tag.clone()))?;
            let raw = &area[entry.position..entry.position + entry.length];
            fields.push(decode_field(def, raw, offset)?);
        }
        self.offset += leader.record_length;
        Ok(Some(Record { fields }))
    }
}

fn read_ddr(bytes: &[u8]) -> Result<(usize, HashMap<String, Arc<FieldDef>>), DdfError> {
    let (leader, dir) =
        iso8211::parse_header(bytes).map_err(|error| DdfError::Record { offset: 0, error })?;
    if leader.kind != RecordKind::Descriptive {
        return Err(DdfError::NoDescriptiveRecord);
    }
    let area = &bytes[leader.field_area_start..leader.record_length];
    let mut defs = HashMap::new();
    for entry in &dir {
        let raw = &area[entry.position..entry.position + entry.length];
        // Field 0000 is the file control field: it describes the tree, not data.
        if entry.tag == "0000" {
            continue;
        }
        let def = parse_field_def(&entry.tag, raw, leader.field_control_length)?;
        defs.insert(entry.tag.clone(), Arc::new(def));
    }
    Ok((leader.record_length, defs))
}

fn bad_def(tag: &str, reason: &'static str) -> DdfError {
    DdfError::BadFieldDef {
        tag: tag.to_string(),
        reason,
    }
}

/// Parses one DDR field description.
pub fn parse_field_def(tag: &str, raw: &[u8], control_len: usize) -> Result<FieldDef, DdfError> {
    let raw = raw.strip_suffix(&[FIELD_TERMINATOR]).unwrap_or(raw);
    let controls = raw
        .get(..control_len)
        .ok_or_else(|| bad_def(tag, "shorter than its field controls"))?;
    let lexical_level = match controls.get(6..9) {
        Some(b"-A ") => 1,
        Some(b"%/@") => 2,
        _ => 0,
    };
    let rest = &raw[control_len..];
    let mut parts = rest.split(|&b| b == UNIT_TERMINATOR);
    let name = latin1(parts.next().unwrap_or_default());
    let labels = latin1(parts.next().unwrap_or_default());
    let formats = latin1(parts.next().unwrap_or_default());

    let (fixed, repeat) = match labels.split_once('*') {
        Some((a, b)) => (a, b),
        None => (labels.as_str(), ""),
    };
    let split = |s: &str| -> Vec<String> {
        s.split('!')
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect()
    };
    let mut fixed_labels = split(fixed);
    let repeat_labels = split(repeat);
    let mut formats = if formats.trim().is_empty() {
        Vec::new()
    } else {
        parse_formats(&formats).ok_or_else(|| bad_def(tag, "malformed format controls"))?
    };
    let label_count = fixed_labels.len() + repeat_labels.len();
    if label_count == 0 {
        // An elementary field such as 0001: one unnamed subfield per format.
        if formats.is_empty() {
            formats.push(SubfieldFormat {
                kind: SubfieldKind::Char,
                width: None,
            });
        }
        fixed_labels = vec![String::new(); formats.len()];
    } else if formats.is_empty() {
        return Err(bad_def(tag, "labels without format controls"));
    } else if formats.len() < label_count {
        if label_count % formats.len() != 0 {
            return Err(bad_def(tag, "labels and formats do not match"));
        }
        let cycle = formats.clone();
        formats = cycle.iter().copied().cycle().take(label_count).collect();
    } else if formats.len() > label_count {
        return Err(bad_def(tag, "more formats than labels"));
    }
    Ok(FieldDef {
        tag: tag.to_string(),
        name,
        fixed_labels,
        repeat_labels,
        formats,
        lexical_level,
    })
}

/// Parses format controls such as `(b11,b14,2b12,A(3),I(5),3(A,R))`.
pub fn parse_formats(s: &str) -> Option<Vec<SubfieldFormat>> {
    parse_formats_nested(s, 0)
}

/// Deepest nesting of format groups accepted; real files use one or two.
const MAX_FORMAT_DEPTH: usize = 8;
/// Most subfield formats one field may expand to.
const MAX_FORMATS: usize = 10_000;

fn parse_formats_nested(s: &str, depth: usize) -> Option<Vec<SubfieldFormat>> {
    if depth > MAX_FORMAT_DEPTH {
        return None;
    }
    let s = s.trim();
    let inner = s
        .strip_prefix('(')
        .and_then(|t| t.strip_suffix(')'))
        .unwrap_or(s);
    let mut out = Vec::new();
    for item in split_top_level(inner)? {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        let digits_end = item
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(item.len());
        let repeat: usize = if digits_end == 0 {
            1
        } else {
            item[..digits_end].parse().ok()?
        };
        if repeat == 0 || repeat > 10_000 {
            return None;
        }
        let body = &item[digits_end..];
        let group = if body.starts_with('(') {
            parse_formats_nested(body, depth + 1)?
        } else {
            vec![parse_one_format(body)?]
        };
        for _ in 0..repeat {
            if out.len() + group.len() > MAX_FORMATS {
                return None;
            }
            out.extend_from_slice(&group);
        }
    }
    Some(out)
}

fn split_top_level(s: &str) -> Option<Vec<&str>> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            ',' if depth == 0 => {
                parts.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    parts.push(&s[start..]);
    Some(parts)
}

fn parse_one_format(s: &str) -> Option<SubfieldFormat> {
    let mut chars = s.chars();
    let head = chars.next()?;
    let rest = chars.as_str();
    let width_in_parens = |r: &str| -> Option<Option<usize>> {
        if r.is_empty() {
            return Some(None);
        }
        let w: usize = r
            .strip_prefix('(')?
            .strip_suffix(')')?
            .trim()
            .parse()
            .ok()?;
        if w == 0 || w > 1_000_000 {
            return None;
        }
        Some(Some(w))
    };
    match head {
        'A' => Some(SubfieldFormat {
            kind: SubfieldKind::Char,
            width: width_in_parens(rest)?,
        }),
        'I' => Some(SubfieldFormat {
            kind: SubfieldKind::IntText,
            width: width_in_parens(rest)?,
        }),
        'R' => Some(SubfieldFormat {
            kind: SubfieldKind::RealText,
            width: width_in_parens(rest)?,
        }),
        'B' => {
            let bits = width_in_parens(rest)??;
            if bits % 8 != 0 {
                return None;
            }
            Some(SubfieldFormat {
                kind: SubfieldKind::Bits,
                width: Some(bits / 8),
            })
        }
        'b' => {
            let mut d = rest.chars();
            let class = d.next()?;
            let size = d.next()?.to_digit(10)? as usize;
            if !d.as_str().is_empty() {
                return None;
            }
            let kind = match (class, size) {
                ('1', 1 | 2 | 4 | 8) => SubfieldKind::UnsignedBinary,
                ('2', 1 | 2 | 4 | 8) => SubfieldKind::SignedBinary,
                ('4', 4 | 8) => SubfieldKind::FloatBinary,
                _ => return None,
            };
            Some(SubfieldFormat {
                kind,
                width: Some(size),
            })
        }
        _ => None,
    }
}

fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| char::from(b)).collect()
}

fn ucs2(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    String::from_utf16_lossy(&units)
}

struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Cursor<'_> {
    fn remaining(&self) -> usize {
        self.bytes.len() - self.pos
    }

    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let end = self.pos.checked_add(n)?;
        let s = self.bytes.get(self.pos..end)?;
        self.pos = end;
        Some(s)
    }

    /// Reads up to a unit terminator (1 byte, or 2 bytes at lexical level 2).
    fn take_variable(&mut self, wide: bool) -> &[u8] {
        let start = self.pos;
        if wide {
            let mut i = start;
            while i + 1 < self.bytes.len() {
                let (a, b) = (self.bytes[i], self.bytes[i + 1]);
                if (a == UNIT_TERMINATOR || a == FIELD_TERMINATOR) && b == 0 {
                    self.pos = i + 2;
                    return &self.bytes[start..i];
                }
                i += 2;
            }
            self.pos = self.bytes.len();
            &self.bytes[start..]
        } else {
            match self.bytes[start..]
                .iter()
                .position(|&b| b == UNIT_TERMINATOR || b == FIELD_TERMINATOR)
            {
                Some(i) => {
                    self.pos = start + i + 1;
                    &self.bytes[start..start + i]
                }
                None => {
                    self.pos = self.bytes.len();
                    &self.bytes[start..]
                }
            }
        }
    }
}

fn decode_value(fmt: SubfieldFormat, cur: &mut Cursor<'_>, wide: bool) -> Option<Value> {
    use SubfieldKind::*;
    let raw = match fmt.width {
        Some(w) => cur.take(w)?,
        None => cur.take_variable(wide && fmt.kind == Char),
    };
    Some(match fmt.kind {
        Char => {
            let text = if wide && fmt.width.is_none() {
                ucs2(raw)
            } else {
                latin1(raw)
            };
            if text.is_empty() {
                Value::Empty
            } else {
                Value::Text(text)
            }
        }
        IntText => {
            let t = latin1(raw);
            let t = t.trim();
            if t.is_empty() {
                Value::Empty
            } else {
                Value::Int(t.parse().ok()?)
            }
        }
        RealText => {
            let t = latin1(raw);
            let t = t.trim();
            if t.is_empty() {
                Value::Empty
            } else {
                Value::Real(t.parse().ok()?)
            }
        }
        Bits => Value::Bytes(raw.to_vec()),
        UnsignedBinary => {
            let mut b = [0u8; 8];
            b[..raw.len()].copy_from_slice(raw);
            Value::Int(i64::try_from(u64::from_le_bytes(b)).ok()?)
        }
        SignedBinary => Value::Int(match raw.len() {
            1 => i64::from(raw[0] as i8),
            2 => i64::from(i16::from_le_bytes([raw[0], raw[1]])),
            4 => i64::from(i32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]])),
            8 => i64::from_le_bytes(raw.try_into().ok()?),
            _ => return None,
        }),
        FloatBinary => Value::Real(match raw.len() {
            4 => f64::from(f32::from_le_bytes(raw.try_into().ok()?)),
            8 => f64::from_le_bytes(raw.try_into().ok()?),
            _ => return None,
        }),
    })
}

/// Decodes one field's bytes (terminator included or not) using its definition.
pub fn decode_field(def: &Arc<FieldDef>, raw: &[u8], offset: usize) -> Result<Field, DdfError> {
    let bad = |reason| DdfError::BadField {
        tag: def.tag.clone(),
        offset,
        reason,
    };
    let body = raw.strip_suffix(&[FIELD_TERMINATOR]).unwrap_or(raw);
    let wide = def.lexical_level == 2;
    let mut cur = Cursor {
        bytes: body,
        pos: 0,
    };
    let nfixed = def.fixed_labels.len();
    let mut values = Vec::with_capacity(nfixed);
    for fmt in &def.formats[..nfixed] {
        values.push(
            decode_value(*fmt, &mut cur, wide)
                .ok_or_else(|| bad("bad or truncated fixed subfield"))?,
        );
    }
    let mut groups = Vec::new();
    if def.repeats() {
        let group_fmts = &def.formats[nfixed..];
        while cur.remaining() > 0 {
            // A lone trailing field terminator at level 2 leaves one padding byte.
            if cur.remaining() == 1 && wide {
                break;
            }
            let before = cur.pos;
            let mut group = Vec::with_capacity(group_fmts.len());
            for fmt in group_fmts {
                group.push(
                    decode_value(*fmt, &mut cur, wide)
                        .ok_or_else(|| bad("bad or truncated repeating subfield"))?,
                );
            }
            if cur.pos == before {
                return Err(bad("repeating group consumed no bytes"));
            }
            groups.push(group);
        }
    }
    Ok(Field {
        def: Arc::clone(def),
        values,
        groups,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_s57_style_formats() {
        let f = parse_formats("(b11,b14,2b11,2b12,b11)").expect("valid");
        assert_eq!(f.len(), 7);
        assert_eq!(f[1].kind, SubfieldKind::UnsignedBinary);
        assert_eq!(f[1].width, Some(4));
        let f = parse_formats("(A(2),I(10),3A,A(3),4R)").expect("valid");
        assert_eq!(f.len(), 10);
        assert_eq!(f[0].width, Some(2));
        assert_eq!(f[2].width, None);
        let f = parse_formats("(B(40),b11,2(b12,A))").expect("valid");
        assert_eq!(f.len(), 6);
        assert_eq!(f[0].width, Some(5));
    }

    #[test]
    fn rejects_bad_formats() {
        assert!(parse_formats("(9999(9999(9999(A))))").is_none());
        let deep = format!("{}A{}", "(".repeat(5000), ")".repeat(5000));
        for s in [
            "(b13)", "(A(0))", "((A)", "(B(7))", "(Z)", "(0A)", "(b4)", &deep,
        ] {
            assert!(parse_formats(s).is_none(), "{s}");
        }
    }

    #[test]
    fn decodes_repeating_field() {
        let raw = b"1600;&   Attribute field\x1f*ATTL!ATVL\x1f(b12,A)\x1e";
        let def = Arc::new(parse_field_def("ATTF", raw, 9).expect("valid"));
        assert!(def.repeats());
        let body = [87u8, 0, b'-', b'5', 0x1f, 88, 0, b'0', 0x1f, 0x1e];
        let f = decode_field(&def, &body, 0).expect("valid");
        assert_eq!(f.groups.len(), 2);
        assert_eq!(f.group_get(&f.groups[0], "ATTL"), Some(&Value::Int(87)));
        assert_eq!(
            f.group_get(&f.groups[0], "ATVL"),
            Some(&Value::Text("-5".into()))
        );
        assert_eq!(
            f.group_get(&f.groups[1], "ATVL"),
            Some(&Value::Text("0".into()))
        );
    }

    #[test]
    fn decodes_signed_coordinates() {
        let raw = b"2000;&   2-D coordinate field\x1f*YCOO!XCOO\x1f(2b24)\x1e";
        let def = Arc::new(parse_field_def("SG2D", raw, 9).expect("valid"));
        let mut body = Vec::new();
        body.extend_from_slice(&(-16_249_333i32).to_le_bytes());
        body.extend_from_slice(&30_489_713i32.to_le_bytes());
        body.push(0x1e);
        let f = decode_field(&def, &body, 0).expect("valid");
        assert_eq!(
            f.groups,
            vec![vec![Value::Int(-16_249_333), Value::Int(30_489_713)]]
        );
    }

    #[test]
    fn decodes_ucs2_text() {
        let raw = b"1600;&%/@National attribute field\x1f*ATTL!ATVL\x1f(b12,A)\x1e";
        let def = Arc::new(parse_field_def("NATF", raw, 9).expect("valid"));
        assert_eq!(def.lexical_level, 2);
        let mut body = vec![10u8, 0];
        for u in "Île".encode_utf16() {
            body.extend_from_slice(&u.to_le_bytes());
        }
        body.extend_from_slice(&[0x1f, 0, 0x1e, 0]);
        let f = decode_field(&def, &body, 0).expect("valid");
        assert_eq!(
            f.group_get(&f.groups[0], "ATVL"),
            Some(&Value::Text("Île".into()))
        );
    }

    #[test]
    fn truncated_fixed_field_is_an_error() {
        let raw = b"1600;&   Record id\x1f!RCNM!RCID\x1f(b11,b14)\x1e";
        let def = Arc::new(parse_field_def("FRID", raw, 9).expect("valid"));
        assert!(decode_field(&def, &[100, 1, 0], 0).is_err());
    }
}
