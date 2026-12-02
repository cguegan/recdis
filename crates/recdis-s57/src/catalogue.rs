//! S-57 object catalogue: object classes and attributes by code and acronym.
//!
//! The tables come from GDAL's `s57objectclasses.csv` and `s57attributes.csv`
//! (MIT licence, see `catalogue/NOTICE.md`), which transcribe IHO S-57
//! Appendix A. They are data, not code, so a newer catalogue is a file swap.

use std::collections::HashMap;
use std::sync::OnceLock;

const OBJECT_CLASSES_CSV: &str = include_str!("../catalogue/s57objectclasses.csv");
const ATTRIBUTES_CSV: &str = include_str!("../catalogue/s57attributes.csv");
const EXPECTED_INPUT_CSV: &str = include_str!("../catalogue/s57expectedinput.csv");
/// Values added by S-57 supplements after GDAL's table was made, written
/// for Recdis.
const SUPPLEMENT_CSV: &str = include_str!("../catalogue/s57supplement.csv");

/// Geometric primitive an object class may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Primitive {
    /// Point.
    Point,
    /// Line.
    Line,
    /// Area.
    Area,
}

/// One S-57 object class.
#[derive(Debug, Clone, PartialEq)]
pub struct ObjectClass {
    /// Numeric code (OBJL).
    pub code: u16,
    /// Full name, for example "Depth area".
    pub name: String,
    /// Six-character acronym, for example `DEPARE`.
    pub acronym: String,
    /// Attribute acronyms of sets A, B and C.
    pub attributes: Vec<String>,
    /// Class letter: G geo, M meta, C collection, $ cartographic.
    pub class: char,
    /// Allowed primitives.
    pub primitives: Vec<Primitive>,
}

/// Type of an attribute's value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttributeType {
    /// Enumerated (one value from a list).
    Enumerated,
    /// List (several values from a list, comma separated).
    List,
    /// Float.
    Float,
    /// Integer.
    Integer,
    /// Coded string.
    CodedString,
    /// Free text.
    FreeText,
}

/// One S-57 attribute.
#[derive(Debug, Clone, PartialEq)]
pub struct Attribute {
    /// Numeric code (ATTL).
    pub code: u16,
    /// Full name.
    pub name: String,
    /// Six-character acronym, for example `DRVAL1`.
    pub acronym: String,
    /// Value type.
    pub kind: AttributeType,
}

/// The loaded catalogue.
#[derive(Debug)]
pub struct Catalogue {
    classes: HashMap<u16, ObjectClass>,
    class_by_acronym: HashMap<String, u16>,
    attributes: HashMap<u16, Attribute>,
    attribute_by_acronym: HashMap<String, u16>,
    /// Meaning of each enumerated value, by attribute code and value.
    values: HashMap<(u16, u16), String>,
}

impl Catalogue {
    /// The built-in catalogue, parsed on first use.
    pub fn builtin() -> &'static Catalogue {
        static CAT: OnceLock<Catalogue> = OnceLock::new();
        CAT.get_or_init(|| {
            let mut c = Catalogue::parse(OBJECT_CLASSES_CSV, ATTRIBUTES_CSV);
            c.add_values(EXPECTED_INPUT_CSV);
            c.add_values(SUPPLEMENT_CSV);
            c
        })
    }

    /// Parses catalogue tables in GDAL's CSV layout. Bad rows are skipped.
    pub fn parse(object_classes_csv: &str, attributes_csv: &str) -> Catalogue {
        let mut classes = HashMap::new();
        let mut class_by_acronym = HashMap::new();
        for row in csv_rows(object_classes_csv).skip(1) {
            let [code, name, acronym, a, b, c, class, prims] = match <[String; 8]>::try_from(row) {
                Ok(r) => r,
                Err(_) => continue,
            };
            let Ok(code) = code.trim().parse::<u16>() else {
                continue;
            };
            let attributes = [a, b, c]
                .iter()
                .flat_map(|s| s.split(';'))
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
            let primitives = prims
                .split(';')
                .filter_map(|p| match p {
                    "Point" => Some(Primitive::Point),
                    "Line" => Some(Primitive::Line),
                    "Area" => Some(Primitive::Area),
                    _ => None,
                })
                .collect();
            class_by_acronym.insert(acronym.clone(), code);
            classes.insert(
                code,
                ObjectClass {
                    code,
                    name,
                    acronym,
                    attributes,
                    class: class.chars().next().unwrap_or('?'),
                    primitives,
                },
            );
        }
        let mut attributes = HashMap::new();
        let mut attribute_by_acronym = HashMap::new();
        for row in csv_rows(attributes_csv).skip(1) {
            let [code, name, acronym, kind, _class] = match <[String; 5]>::try_from(row) {
                Ok(r) => r,
                Err(_) => continue,
            };
            let Ok(code) = code.trim().parse::<u16>() else {
                continue;
            };
            let kind = match kind.as_str() {
                "E" => AttributeType::Enumerated,
                "L" => AttributeType::List,
                "F" => AttributeType::Float,
                "I" => AttributeType::Integer,
                "A" => AttributeType::CodedString,
                _ => AttributeType::FreeText,
            };
            attribute_by_acronym.insert(acronym.clone(), code);
            attributes.insert(
                code,
                Attribute {
                    code,
                    name,
                    acronym,
                    kind,
                },
            );
        }
        Catalogue {
            classes,
            class_by_acronym,
            attributes,
            attribute_by_acronym,
            values: HashMap::new(),
        }
    }

    /// Adds the meanings of enumerated values from a table in GDAL's
    /// `s57expectedinput.csv` layout (attribute code, value, meaning).
    pub fn add_values(&mut self, expected_input_csv: &str) {
        for row in csv_rows(expected_input_csv).skip(1) {
            let [code, id, meaning] = match <[String; 3]>::try_from(row) {
                Ok(r) => r,
                Err(_) => continue,
            };
            let (Ok(code), Ok(id)) = (code.trim().parse(), id.trim().parse()) else {
                continue;
            };
            self.values.insert((code, id), meaning);
        }
    }

    /// Meaning of one enumerated value, for example "entry prohibited" for
    /// value 7 of RESTRN.
    pub fn value_meaning(&self, attribute: u16, value: u16) -> Option<&str> {
        self.values.get(&(attribute, value)).map(String::as_str)
    }

    /// Object class by code.
    pub fn class(&self, code: u16) -> Option<&ObjectClass> {
        self.classes.get(&code)
    }

    /// Object class by acronym.
    pub fn class_by_acronym(&self, acronym: &str) -> Option<&ObjectClass> {
        self.class_by_acronym
            .get(acronym)
            .and_then(|c| self.classes.get(c))
    }

    /// Attribute by code.
    pub fn attribute(&self, code: u16) -> Option<&Attribute> {
        self.attributes.get(&code)
    }

    /// Attribute by acronym.
    pub fn attribute_by_acronym(&self, acronym: &str) -> Option<&Attribute> {
        self.attribute_by_acronym
            .get(acronym)
            .and_then(|c| self.attributes.get(c))
    }

    /// Number of object classes.
    pub fn class_count(&self) -> usize {
        self.classes.len()
    }

    /// Number of attributes.
    pub fn attribute_count(&self) -> usize {
        self.attributes.len()
    }
}

/// Minimal CSV reader: commas, double-quoted fields, `""` as an escaped quote.
fn csv_rows(text: &str) -> impl Iterator<Item = Vec<String>> + '_ {
    text.lines().filter(|l| !l.trim().is_empty()).map(|line| {
        let mut fields = Vec::new();
        let mut cur = String::new();
        let mut quoted = false;
        let mut chars = line.trim_end_matches('\r').chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '"' if quoted && chars.peek() == Some(&'"') => {
                    cur.push('"');
                    chars.next();
                }
                '"' => quoted = !quoted,
                ',' if !quoted => fields.push(std::mem::take(&mut cur)),
                _ => cur.push(c),
            }
        }
        fields.push(cur);
        fields
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_catalogue_loads() {
        let cat = Catalogue::builtin();
        assert!(cat.class_count() > 150, "{}", cat.class_count());
        assert!(cat.attribute_count() > 150, "{}", cat.attribute_count());
        let depare = cat.class(42).expect("DEPARE");
        assert_eq!(depare.acronym, "DEPARE");
        assert_eq!(depare.primitives, vec![Primitive::Line, Primitive::Area]);
        assert!(depare.attributes.iter().any(|a| a == "DRVAL1"));
        assert_eq!(cat.class_by_acronym("SOUNDG").map(|c| c.code), Some(129));
        let drval1 = cat.attribute(87).expect("DRVAL1");
        assert_eq!(drval1.acronym, "DRVAL1");
        assert_eq!(drval1.kind, AttributeType::Float);
    }

    #[test]
    fn value_meanings() {
        let c = Catalogue::builtin();
        let restrn = c.attribute_by_acronym("RESTRN").expect("RESTRN").code;
        assert_eq!(c.value_meaning(restrn, 7), Some("entry prohibited"));
        let colour = c.attribute_by_acronym("COLOUR").expect("COLOUR").code;
        assert_eq!(c.value_meaning(colour, 3), Some("red"));
        assert_eq!(c.value_meaning(restrn, 999), None);
        // From the supplement table.
        assert_eq!(c.value_meaning(restrn, 16), Some("discharging prohibited"));
    }

    #[test]
    fn quoted_names_keep_their_commas() {
        let cat = Catalogue::builtin();
        assert_eq!(
            cat.class_by_acronym("BCNCAR").map(|c| c.name.as_str()),
            Some("Beacon, cardinal")
        );
    }
}
