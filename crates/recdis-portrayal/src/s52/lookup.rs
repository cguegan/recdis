//! Look-up tables (S-52 Presentation Library Part I, section 10.3): for a
//! feature's class, geometry and attributes, the entry that says how to
//! draw it.

use recdis_model::feature::{AttributeValue, Feature, Primitive};

use super::instruction::Instruction;
use super::settings::{BoundaryStyle, DisplayCategory, MarinerSettings, PointStyle};

/// The five look-up tables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Table {
    /// Points, simplified symbols.
    Simplified,
    /// Points, paper chart symbols.
    PaperChart,
    /// Lines.
    Lines,
    /// Areas with plain boundaries.
    PlainBoundaries,
    /// Areas with symbolised boundaries.
    SymbolizedBoundaries,
}

impl Table {
    /// The table name as the Presentation Library writes it.
    pub fn from_name(s: &str) -> Option<Self> {
        Some(match s {
            "SIMPLIFIED" => Self::Simplified,
            "PAPER_CHART" => Self::PaperChart,
            "LINES" => Self::Lines,
            "PLAIN_BOUNDARIES" => Self::PlainBoundaries,
            "SYMBOLIZED_BOUNDARIES" => Self::SymbolizedBoundaries,
            _ => return None,
        })
    }

    /// The table the mariner's settings select for a primitive.
    pub fn for_feature(primitive: Primitive, s: &MarinerSettings) -> Option<Self> {
        Some(match primitive {
            Primitive::Point => match s.points {
                PointStyle::Simplified => Self::Simplified,
                PointStyle::PaperChart => Self::PaperChart,
            },
            Primitive::Line => Self::Lines,
            Primitive::Area => match s.boundaries {
                BoundaryStyle::Plain => Self::PlainBoundaries,
                BoundaryStyle::Symbolized => Self::SymbolizedBoundaries,
            },
            Primitive::None => return None,
        })
    }
}

/// What an attribute condition asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Expected {
    /// The attribute is present, with any value (written with no value).
    Present,
    /// The attribute is present with an unknown (empty) value (`?`).
    Unknown,
    /// The attribute has this value; lists compare position by position.
    Value(String),
}

/// One attribute condition of an entry.
#[derive(Debug, Clone, PartialEq)]
pub struct Condition {
    /// Attribute code.
    pub attribute: String,
    /// Expected value.
    pub expected: Expected,
}

impl Condition {
    /// Parses `CATLAM1`, `COLOUR3,1`, `DRVAL1` (present) or `BOYSHP?`
    /// (unknown); the code is the first six characters.
    pub fn parse(s: &str) -> Option<Self> {
        let attribute = s.get(..6)?.to_string();
        let rest = &s[6..];
        let expected = match rest {
            "" | " " => Expected::Present,
            "?" => Expected::Unknown,
            v => Expected::Value(v.to_string()),
        };
        Some(Self {
            attribute,
            expected,
        })
    }

    /// Whether a feature meets the condition.
    pub fn matches(&self, f: &Feature) -> bool {
        let Some(v) = f.attribute(&self.attribute) else {
            return false;
        };
        match &self.expected {
            Expected::Present => true,
            Expected::Unknown => matches!(v, AttributeValue::Unknown),
            Expected::Value(want) => value_matches(v, want),
        }
    }
}

fn value_matches(v: &AttributeValue, want: &str) -> bool {
    match v {
        AttributeValue::Unknown => false,
        AttributeValue::Real(x) => want.parse::<f64>().is_ok_and(|w| (w - x).abs() < 1e-9),
        _ => v.to_string() == want,
    }
}

/// One look-up entry.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// Feature class, or `######` for the entry used when a class has none.
    pub class: String,
    /// Table.
    pub table: Table,
    /// Attribute conditions; all must hold.
    pub conditions: Vec<Condition>,
    /// Drawing priority, 0 (first, underneath) to 9.
    pub priority: u8,
    /// Drawn over radar (`O`) rather than under it (`S`).
    pub over_radar: bool,
    /// Display category.
    pub category: DisplayCategory,
    /// Viewing group, for the mariner's finer selection.
    pub viewing_group: u32,
    /// Symbology instructions.
    pub instructions: Vec<Instruction>,
}

/// All entries, in library order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LookupTables {
    entries: Vec<Entry>,
}

impl LookupTables {
    /// Builds the tables from entries in library order.
    pub fn new(entries: Vec<Entry>) -> Self {
        Self { entries }
    }

    /// Number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when there are no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The entries.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Adds entries on top: an entry for the same class, table and
    /// conditions replaces the old one, so a fuller library (the official
    /// one) can override the built-in one entry by entry.
    pub fn overlay(&mut self, other: Self) {
        for e in other.entries {
            if let Some(old) = self
                .entries
                .iter_mut()
                .find(|o| o.class == e.class && o.table == e.table && o.conditions == e.conditions)
            {
                *old = e;
            } else {
                self.entries.push(e);
            }
        }
    }

    /// The entry for a feature in a table. Among the entries of its class
    /// whose conditions all hold, the one with the most conditions wins,
    /// the earliest on a tie; an entry with no conditions is the class
    /// default. A class with no entry falls back to `######`. A class
    /// with no symbolized-boundary entry uses its plain-boundary one, as
    /// the two differ only in how the boundary line is drawn.
    pub fn find(&self, f: &Feature, table: Table) -> Option<&Entry> {
        if table == Table::SymbolizedBoundaries
            && !self
                .entries
                .iter()
                .any(|e| e.table == table && e.class == f.class)
        {
            return self.find(f, Table::PlainBoundaries);
        }
        let best = |class: &str| {
            self.entries
                .iter()
                .filter(|e| e.table == table && e.class == class)
                .filter(|e| e.conditions.iter().all(|c| c.matches(f)))
                .fold(None, |best: Option<&Entry>, e| match best {
                    Some(b) if b.conditions.len() >= e.conditions.len() => Some(b),
                    _ => Some(e),
                })
        };
        best(&f.class).or_else(|| best("######"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use recdis_model::feature::Attribute;
    use recdis_model::geometry::Geometry;

    fn feature(class: &str, attrs: &[(&str, AttributeValue)]) -> Feature {
        Feature {
            id: None,
            class: class.into(),
            primitive: Primitive::Point,
            skin_of_earth: false,
            attributes: attrs
                .iter()
                .map(|(c, v)| Attribute {
                    code: (*c).into(),
                    value: v.clone(),
                })
                .collect(),
            geometry: Geometry::None,
            relations: Vec::new(),
            boundary: None,
        }
    }

    fn entry(class: &str, conds: &[&str], sy: &str) -> Entry {
        Entry {
            class: class.into(),
            table: Table::PaperChart,
            conditions: conds
                .iter()
                .map(|c| Condition::parse(c).expect("condition"))
                .collect(),
            priority: 8,
            over_radar: true,
            category: DisplayCategory::Base,
            viewing_group: 27010,
            instructions: Instruction::parse_all(&format!("SY({sy})")).expect("instruction"),
        }
    }

    fn symbol(e: Option<&Entry>) -> String {
        match e.map(|e| &e.instructions[0]) {
            Some(Instruction::Symbol { name, .. }) => name.clone(),
            other => format!("{other:?}"),
        }
    }

    #[test]
    fn symbolized_boundaries_fall_back_to_plain() {
        let area = |class, table, sy| Entry {
            table,
            ..entry(class, &[], sy)
        };
        let t = LookupTables::new(vec![
            area("CTNARE", Table::PlainBoundaries, "CTNARE51"),
            area("ACHARE", Table::PlainBoundaries, "ACHARE02"),
            area("ACHARE", Table::SymbolizedBoundaries, "ACHARE51"),
        ]);
        let f = |class| feature(class, &[]);
        let sym = Table::SymbolizedBoundaries;
        assert_eq!(symbol(t.find(&f("CTNARE"), sym)), "CTNARE51");
        assert_eq!(symbol(t.find(&f("ACHARE"), sym)), "ACHARE51");
    }

    #[test]
    fn most_specific_match_wins() {
        let t = LookupTables::new(vec![
            entry("BOYLAT", &[], "BOYDEF03"),
            entry("BOYLAT", &["BOYSHP2"], "BOYCON01"),
            entry("BOYLAT", &["BOYSHP2", "COLOUR3"], "BOYCON60"),
            entry("BOYLAT", &["BOYSHP?"], "BOYUNK01"),
            entry("######", &[], "QUESMRK1"),
        ]);
        use AttributeValue as V;
        let red_can = feature(
            "BOYLAT",
            &[
                ("BOYSHP", V::Enumeration(2)),
                ("COLOUR", V::List(vec![Some(3)])),
            ],
        );
        assert_eq!(symbol(t.find(&red_can, Table::PaperChart)), "BOYCON60");
        let green_can = feature(
            "BOYLAT",
            &[
                ("BOYSHP", V::Enumeration(2)),
                ("COLOUR", V::List(vec![Some(4)])),
            ],
        );
        assert_eq!(symbol(t.find(&green_can, Table::PaperChart)), "BOYCON01");
        let unknown_shape = feature("BOYLAT", &[("BOYSHP", V::Unknown)]);
        assert_eq!(
            symbol(t.find(&unknown_shape, Table::PaperChart)),
            "BOYUNK01"
        );
        assert_eq!(
            symbol(t.find(&feature("BOYLAT", &[]), Table::PaperChart)),
            "BOYDEF03"
        );
        assert_eq!(
            symbol(t.find(&feature("XXXXXX", &[]), Table::PaperChart)),
            "QUESMRK1"
        );
        assert!(t.find(&red_can, Table::Simplified).is_none());
    }

    #[test]
    fn lists_compare_in_order_and_overlay_replaces() {
        use AttributeValue as V;
        let mut t = LookupTables::new(vec![entry("BOYLAT", &["COLOUR3,4,3"], "BOYPRT01")]);
        let rgr = feature(
            "BOYLAT",
            &[("COLOUR", V::List(vec![Some(3), Some(4), Some(3)]))],
        );
        let grg = feature(
            "BOYLAT",
            &[("COLOUR", V::List(vec![Some(4), Some(3), Some(4)]))],
        );
        assert_eq!(symbol(t.find(&rgr, Table::PaperChart)), "BOYPRT01");
        assert!(t.find(&grg, Table::PaperChart).is_none());
        t.overlay(LookupTables::new(vec![entry(
            "BOYLAT",
            &["COLOUR3,4,3"],
            "BOYPRT99",
        )]));
        assert_eq!(
            (t.len(), symbol(t.find(&rgr, Table::PaperChart))),
            (1, "BOYPRT99".into())
        );
    }
}
