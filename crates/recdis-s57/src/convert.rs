//! Converting an S-57 cell (after updates) into the product-neutral model.

use recdis_model::feature::{
    Attribute, AttributeValue, Dataset, Feature, FeatureId, Primitive, Relation, Role, UsageBand,
};
use recdis_model::geometry::{BBox, Geometry};

use crate::catalogue::{AttributeType, Catalogue};
use crate::geometry::{GeometryError, area_boundary, feature_geometry};
use crate::s57::{CellFile, FeaturePrimitive, FeatureRecord, RawAttribute};

/// A feature whose geometry could not be built. The feature is still in the
/// dataset, with no geometry, so one bad edge does not hide a whole cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeometryProblem {
    /// Feature record identifier.
    pub rcid: u32,
    /// What went wrong.
    pub error: GeometryError,
}

/// Converts a cell, with its updates already applied, into a [`Dataset`].
///
/// Attribute values are typed from the built-in S-57 object catalogue.
/// Codes the catalogue does not know are kept as text under their number.
pub fn to_dataset(cell: &CellFile) -> (Dataset, Vec<GeometryProblem>) {
    let cat = Catalogue::builtin();
    let mut problems = Vec::new();
    let mut bbox: Option<BBox> = None;
    let features = cell
        .features
        .iter()
        .map(|f| {
            let geometry = feature_geometry(cell, f).unwrap_or_else(|error| {
                problems.push(GeometryProblem {
                    rcid: f.rcid,
                    error,
                });
                Geometry::None
            });
            if let Some(b) = geometry.bbox() {
                bbox = Some(bbox.map_or(b, |a| a.union(b)));
            }
            let mut feature = to_feature(cat, f, geometry);
            feature.boundary = area_boundary(cell, f).ok().flatten();
            feature
        })
        .collect();
    let ds = &cell.dataset;
    let name = ds.name.split('.').next().unwrap_or(&ds.name).to_string();
    let dataset = Dataset {
        name,
        edition: ds.edition,
        update: ds.update,
        issue_date: ds.issue_date.clone(),
        usage: UsageBand::from_number(ds.intended_usage),
        compilation_scale: ds.compilation_scale,
        bbox,
        features,
    };
    (dataset, problems)
}

fn to_feature(cat: &Catalogue, f: &FeatureRecord, geometry: Geometry) -> Feature {
    let class = cat
        .class(f.objl)
        .map_or_else(|| f.objl.to_string(), |c| c.acronym.clone());
    let primitive = match f.prim {
        FeaturePrimitive::Point => Primitive::Point,
        FeaturePrimitive::Line => Primitive::Line,
        FeaturePrimitive::Area => Primitive::Area,
        FeaturePrimitive::None | FeaturePrimitive::Other(_) => Primitive::None,
    };
    let attributes = f
        .attributes
        .iter()
        .chain(&f.national_attributes)
        .map(|a| to_attribute(cat, a))
        .collect();
    let relations = f
        .related
        .iter()
        .filter_map(|p| {
            let role = match p.rind {
                1 => Role::Master,
                2 => Role::Slave,
                3 => Role::Peer,
                _ => return None,
            };
            Some(Relation {
                target: FeatureId {
                    agency: p.lnam.agen,
                    number: p.lnam.fidn,
                    subdivision: p.lnam.fids,
                },
                role,
            })
        })
        .collect();
    Feature {
        id: f.name.map(|n| FeatureId {
            agency: n.agen,
            number: n.fidn,
            subdivision: n.fids,
        }),
        class,
        primitive,
        skin_of_earth: f.grup == 1,
        attributes,
        geometry,
        relations,
        boundary: None,
    }
}

fn to_attribute(cat: &Catalogue, a: &RawAttribute) -> Attribute {
    let Some(def) = cat.attribute(a.code) else {
        return Attribute {
            code: a.code.to_string(),
            value: text_or_unknown(&a.value),
        };
    };
    Attribute {
        code: def.acronym.clone(),
        value: typed_value(def.kind, &a.value),
    }
}

fn text_or_unknown(s: &str) -> AttributeValue {
    if s.is_empty() {
        AttributeValue::Unknown
    } else {
        AttributeValue::Text(s.to_string())
    }
}

/// Types one encoded value. A value that does not parse as its type is kept
/// as text, so nothing the cell holds is lost.
pub fn typed_value(kind: AttributeType, raw: &str) -> AttributeValue {
    let s = raw.trim();
    if s.is_empty() {
        return AttributeValue::Unknown;
    }
    let parsed = match kind {
        AttributeType::Enumerated => s.parse().ok().map(AttributeValue::Enumeration),
        AttributeType::List => s
            .split(',')
            .map(|c| match c.trim() {
                "" => Ok(None),
                c => c.parse::<u16>().map(Some),
            })
            .collect::<Result<Vec<_>, _>>()
            .ok()
            .map(AttributeValue::List),
        AttributeType::Float => s.parse().ok().map(AttributeValue::Real),
        AttributeType::Integer => s.parse().ok().map(AttributeValue::Integer),
        AttributeType::CodedString | AttributeType::FreeText => None,
    };
    parsed.unwrap_or_else(|| AttributeValue::Text(raw.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_typed_by_the_catalogue() {
        use AttributeType as T;
        use AttributeValue as V;
        assert_eq!(typed_value(T::Enumerated, "3"), V::Enumeration(3));
        assert_eq!(typed_value(T::List, "1,4"), V::List(vec![Some(1), Some(4)]));
        assert_eq!(typed_value(T::List, ",4"), V::List(vec![None, Some(4)]));
        assert_eq!(typed_value(T::Float, "-5.2"), V::Real(-5.2));
        assert_eq!(typed_value(T::Integer, "12"), V::Integer(12));
        assert_eq!(
            typed_value(T::FreeText, "Key West"),
            V::Text("Key West".into())
        );
        assert_eq!(typed_value(T::Float, ""), V::Unknown);
        // Malformed values survive as text.
        assert_eq!(typed_value(T::Enumerated, "x"), V::Text("x".into()));
    }
}
