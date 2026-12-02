//! Product-neutral features and datasets, after the S-100 General Feature
//! Model.
//!
//! A chart reader (S-57 now, S-101 later) converts its cells into a
//! [`Dataset`]. Portrayal, route checking and the chart store only ever see
//! these types, so a new product needs a new reader and nothing else.

use std::fmt;

use crate::geometry::{BBox, Geometry};

/// A feature's world-wide identifier: producing agency, feature number and
/// subdivision (the S-57 LNAM, the S-100 feature identifier).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FeatureId {
    /// Producing agency code.
    pub agency: u16,
    /// Feature number.
    pub number: u32,
    /// Feature subdivision.
    pub subdivision: u16,
}

impl fmt::Display for FeatureId {
    /// Writes the 16 hex digits GDAL prints as LNAM.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:04X}{:08X}{:04X}",
            self.agency, self.number, self.subdivision
        )
    }
}

/// The geometric primitive a feature is encoded with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Primitive {
    /// Point (or soundings).
    Point,
    /// Curve.
    Line,
    /// Surface.
    Area,
    /// No geometry (meta and collection features).
    None,
}

/// A typed attribute value.
#[derive(Debug, Clone, PartialEq)]
pub enum AttributeValue {
    /// The attribute is present but its value is unknown (an empty S-57
    /// value). S-52 treats this differently from a missing attribute.
    Unknown,
    /// One code from an enumeration.
    Enumeration(u16),
    /// Several codes from an enumeration. A position may be empty: S-57
    /// pairs lists by position (NATSUR with NATQUA), so `,4` means "no
    /// qualifier for the first surface, 4 for the second".
    List(Vec<Option<u16>>),
    /// A real number.
    Real(f64),
    /// An integer.
    Integer(i64),
    /// Text, coded or free.
    Text(String),
}

impl AttributeValue {
    /// The value as a real number, when it is numeric.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Real(v) => Some(*v),
            #[allow(clippy::cast_precision_loss)]
            Self::Integer(v) => Some(*v as f64),
            Self::Enumeration(v) => Some(f64::from(*v)),
            _ => None,
        }
    }

    /// The value as enumeration codes (one for an enumeration, any number
    /// for a list, empty positions left out).
    pub fn codes(&self) -> Vec<u16> {
        match self {
            Self::Enumeration(v) => vec![*v],
            Self::List(v) => v.iter().flatten().copied().collect(),
            _ => Vec::new(),
        }
    }

    /// The value as text, when it is text.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Text(s) => Some(s),
            _ => None,
        }
    }
}

impl fmt::Display for AttributeValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown => Ok(()),
            Self::Enumeration(v) => write!(f, "{v}"),
            Self::List(v) => {
                for (i, c) in v.iter().enumerate() {
                    if i > 0 {
                        f.write_str(",")?;
                    }
                    if let Some(c) = c {
                        write!(f, "{c}")?;
                    }
                }
                Ok(())
            }
            Self::Real(v) => write!(f, "{v}"),
            Self::Integer(v) => write!(f, "{v}"),
            Self::Text(s) => f.write_str(s),
        }
    }
}

/// One attribute: its code (for example `DRVAL1`) and value.
#[derive(Debug, Clone, PartialEq)]
pub struct Attribute {
    /// Attribute code as the product's catalogue names it.
    pub code: String,
    /// The value.
    pub value: AttributeValue,
}

/// How a feature relates to another (S-57 RIND).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// This feature is the master of the other (for example a buoy and its light).
    Master,
    /// This feature is a slave of the other.
    Slave,
    /// Peer of the other (collections).
    Peer,
}

/// A relation to another feature of the same dataset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Relation {
    /// The other feature.
    pub target: FeatureId,
    /// The role of the other feature seen from this one.
    pub role: Role,
}

/// One feature.
#[derive(Debug, Clone, PartialEq)]
pub struct Feature {
    /// World-wide identifier, when the product gives one.
    pub id: Option<FeatureId>,
    /// Feature class code, for example `DEPARE`.
    pub class: String,
    /// Encoded primitive.
    pub primitive: Primitive,
    /// True for the skin of the earth (S-57 group 1): areas that cover the
    /// cell without overlap, such as depth and land areas.
    pub skin_of_earth: bool,
    /// Attributes in the order the cell holds them.
    pub attributes: Vec<Attribute>,
    /// Geometry in WGS 84 degrees.
    pub geometry: Geometry,
    /// Relations to other features.
    pub relations: Vec<Relation>,
    /// For an area whose boundary is partly hidden, the parts to draw, as
    /// line strings. S-57 hides edges that are masked or that run along
    /// the cell's data limit, so an area cut by the cell edge shows no line
    /// there. The lines keep the product's direction: for S-57, the area
    /// is on their right. `None` when the whole boundary shows (draw the
    /// rings of the geometry).
    pub boundary: Option<Vec<Vec<crate::geometry::LonLat>>>,
}

impl Feature {
    /// An attribute's value by code.
    pub fn attribute(&self, code: &str) -> Option<&AttributeValue> {
        self.attributes
            .iter()
            .find(|a| a.code == code)
            .map(|a| &a.value)
    }
}

/// Navigational purpose of a cell, which decides the display scales it
/// serves (S-57 INTU, S-101 maximum display scale).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum UsageBand {
    /// 1: overview.
    Overview = 1,
    /// 2: general.
    General = 2,
    /// 3: coastal.
    Coastal = 3,
    /// 4: approach.
    Approach = 4,
    /// 5: harbour.
    Harbour = 5,
    /// 6: berthing.
    Berthing = 6,
}

impl UsageBand {
    /// All bands, coarsest first.
    pub const ALL: [Self; 6] = [
        Self::Overview,
        Self::General,
        Self::Coastal,
        Self::Approach,
        Self::Harbour,
        Self::Berthing,
    ];

    /// The band for an S-57 INTU value 1 to 6.
    pub fn from_number(n: u8) -> Option<Self> {
        Self::ALL.get(usize::from(n).checked_sub(1)?).copied()
    }

    /// The band's number, 1 to 6.
    pub fn number(self) -> u8 {
        self as u8
    }

    /// Smallest display scale denominator the band is meant for. A chart
    /// shown at a smaller scale (larger denominator) than this is
    /// "underscale" and a coarser band should be used instead.
    ///
    /// These are the usage band ranges of the IHO ENC Scale Minimum
    /// guidance (S-65), rounded to the standard ECDIS range scales.
    pub fn max_scale_denominator(self) -> u32 {
        match self {
            Self::Overview => u32::MAX,
            Self::General => 1_500_000,
            Self::Coastal => 350_000,
            Self::Approach => 90_000,
            Self::Harbour => 22_000,
            Self::Berthing => 4_000,
        }
    }

    /// The finest band meant for a display scale denominator.
    pub fn for_scale(denominator: u32) -> Self {
        Self::ALL
            .iter()
            .rev()
            .copied()
            .find(|b| denominator <= b.max_scale_denominator())
            .unwrap_or(Self::Overview)
    }
}

/// One cell (dataset) after updates, in product-neutral form.
#[derive(Debug, Clone, PartialEq)]
pub struct Dataset {
    /// Cell name without extension, for example `US5FL14M`.
    pub name: String,
    /// Edition number.
    pub edition: u32,
    /// Last update applied, 0 for none.
    pub update: u32,
    /// Issue date of the last update or edition, `YYYYMMDD`.
    pub issue_date: String,
    /// Navigational purpose.
    pub usage: Option<UsageBand>,
    /// Compilation scale denominator (for example 20000 for 1:20 000).
    pub compilation_scale: u32,
    /// Bounding box of every feature.
    pub bbox: Option<BBox>,
    /// Features in the order the cell holds them.
    pub features: Vec<Feature>,
}

impl Dataset {
    /// Features of one class.
    pub fn features_of<'a>(&'a self, class: &'a str) -> impl Iterator<Item = &'a Feature> + 'a {
        self.features.iter().filter(move |f| f.class == class)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_id_prints_like_gdal_lnam() {
        let id = FeatureId {
            agency: 0xFFFF,
            number: 0x7F4F_1045,
            subdivision: 0x02D3,
        };
        assert_eq!(id.to_string(), "FFFF7F4F104502D3");
    }

    #[test]
    fn usage_band_for_display_scale() {
        assert_eq!(UsageBand::for_scale(3_000), UsageBand::Berthing);
        assert_eq!(UsageBand::for_scale(12_000), UsageBand::Harbour);
        assert_eq!(UsageBand::for_scale(50_000), UsageBand::Approach);
        assert_eq!(UsageBand::for_scale(200_000), UsageBand::Coastal);
        assert_eq!(UsageBand::for_scale(1_000_000), UsageBand::General);
        assert_eq!(UsageBand::for_scale(10_000_000), UsageBand::Overview);
        assert_eq!(UsageBand::from_number(5), Some(UsageBand::Harbour));
        assert_eq!(UsageBand::from_number(0), None);
        assert_eq!(UsageBand::from_number(7), None);
    }

    #[test]
    fn attribute_value_views() {
        assert_eq!(
            AttributeValue::List(vec![Some(1), Some(3)]).to_string(),
            "1,3"
        );
        let paired = AttributeValue::List(vec![None, Some(4)]);
        assert_eq!(paired.to_string(), ",4");
        assert_eq!(paired.codes(), vec![4]);
        assert_eq!(AttributeValue::Enumeration(4).codes(), vec![4]);
        assert_eq!(AttributeValue::Integer(7).as_f64(), Some(7.0));
        assert_eq!(AttributeValue::Unknown.as_f64(), None);
    }
}
