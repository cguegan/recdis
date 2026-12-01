//! Building feature geometry from S-57 chain-node topology.
//!
//! Points come from nodes, lines from chains of edges, and areas from rings
//! of edges. Rings are assembled on the raw integer coordinates, so joining
//! edge ends is exact and never depends on floating-point tolerance.

use std::fmt;

use crate::s57::{CellFile, FeaturePrimitive, FeatureRecord, VectorKey, VectorKind};

/// A position in degrees, longitude first (x, y) as GIS tools print it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LonLat {
    /// Longitude in degrees, east positive.
    pub lon: f64,
    /// Latitude in degrees, north positive.
    pub lat: f64,
}

/// A sounding: position and depth in metres (positive down).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sounding {
    /// Position of the sounding.
    pub pos: LonLat,
    /// Depth in metres.
    pub depth: f64,
}

/// One polygon: an exterior ring and its holes. Rings are closed (the first
/// point is repeated at the end).
#[derive(Debug, Clone, PartialEq)]
pub struct Polygon {
    /// Exterior ring.
    pub exterior: Vec<LonLat>,
    /// Interior rings (holes).
    pub holes: Vec<Vec<LonLat>>,
}

/// Geometry of one feature.
#[derive(Debug, Clone, PartialEq)]
pub enum Geometry {
    /// The feature has no geometry (meta and collection objects).
    None,
    /// One point.
    Point(LonLat),
    /// Soundings (a sounding feature holds many).
    Soundings(Vec<Sounding>),
    /// One or more line strings.
    Lines(Vec<Vec<LonLat>>),
    /// One or more polygons.
    Area(Vec<Polygon>),
}

/// Why a feature's geometry could not be built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GeometryError {
    /// A spatial pointer names a vector record that is not in the cell.
    MissingVector(VectorKey),
    /// A node holds no coordinate.
    EmptyNode(VectorKey),
    /// An edge has no begin or end node.
    EdgeWithoutNodes(VectorKey),
    /// The edges of an area do not close into rings.
    OpenRing {
        /// Feature record identifier.
        rcid: u32,
    },
    /// A point or line feature points at the wrong kind of vector record.
    WrongVectorKind(VectorKey),
}

impl fmt::Display for GeometryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingVector(k) => write!(f, "vector {}/{} is not in the cell", k.rcnm, k.rcid),
            Self::EmptyNode(k) => write!(f, "node {}/{} has no coordinate", k.rcnm, k.rcid),
            Self::EdgeWithoutNodes(k) => {
                write!(f, "edge {}/{} has no begin or end node", k.rcnm, k.rcid)
            }
            Self::OpenRing { rcid } => write!(f, "area feature {rcid} does not close"),
            Self::WrongVectorKind(k) => {
                write!(
                    f,
                    "vector {}/{} is the wrong kind for this feature",
                    k.rcnm, k.rcid
                )
            }
        }
    }
}

impl std::error::Error for GeometryError {}

type Raw = (i32, i32); // (y, x) as stored

fn node_coord(cell: &CellFile, key: VectorKey) -> Result<Raw, GeometryError> {
    let v = cell
        .vectors
        .get(&key)
        .ok_or(GeometryError::MissingVector(key))?;
    v.coords_2d
        .first()
        .copied()
        .or_else(|| v.coords_3d.first().map(|&(y, x, _)| (y, x)))
        .ok_or(GeometryError::EmptyNode(key))
}

/// The points of an edge from begin node to end node, reversed if `reverse`.
fn edge_points(cell: &CellFile, key: VectorKey, reverse: bool) -> Result<Vec<Raw>, GeometryError> {
    let e = cell
        .vectors
        .get(&key)
        .ok_or(GeometryError::MissingVector(key))?;
    if e.key.kind() != VectorKind::Edge {
        return Err(GeometryError::WrongVectorKind(key));
    }
    let begin = e.pointers.iter().find(|p| p.topi == 1);
    let end = e.pointers.iter().find(|p| p.topi == 2);
    let (Some(begin), Some(end)) = (begin, end) else {
        return Err(GeometryError::EdgeWithoutNodes(key));
    };
    let mut pts = Vec::with_capacity(e.coords_2d.len() + 2);
    pts.push(node_coord(cell, begin.name)?);
    pts.extend_from_slice(&e.coords_2d);
    pts.push(node_coord(cell, end.name)?);
    if reverse {
        pts.reverse();
    }
    Ok(pts)
}

/// Joins edges into line strings, starting a new part where they do not meet.
fn chain(edges: Vec<Vec<Raw>>) -> Vec<Vec<Raw>> {
    let mut parts: Vec<Vec<Raw>> = Vec::new();
    for e in edges {
        match parts.last_mut() {
            Some(last) if last.last() == e.first() => last.extend_from_slice(&e[1..]),
            _ => parts.push(e),
        }
    }
    parts
}

/// Assembles closed rings from edges in any order and direction.
fn rings(mut edges: Vec<Vec<Raw>>) -> Option<Vec<Vec<Raw>>> {
    let mut out = Vec::new();
    while let Some(mut ring) = edges.pop() {
        // Edges are usually listed in ring order, so try the front first.
        edges.reverse();
        while ring.first() != ring.last() || ring.len() < 4 {
            let end = *ring.last()?;
            let i = edges
                .iter()
                .position(|e| e.first() == Some(&end) || e.last() == Some(&end))?;
            let mut e = edges.remove(i);
            if e.first() != Some(&end) {
                e.reverse();
            }
            ring.extend_from_slice(&e[1..]);
            if ring.len() > 10_000_000 {
                return None;
            }
        }
        edges.reverse();
        out.push(ring);
    }
    Some(out)
}

/// Twice the signed area in raw units (positive counter-clockwise in x, y).
fn signed_area2(ring: &[Raw]) -> f64 {
    ring.windows(2)
        .map(|w| {
            let (y0, x0) = (f64::from(w[0].0), f64::from(w[0].1));
            let (y1, x1) = (f64::from(w[1].0), f64::from(w[1].1));
            x0 * y1 - x1 * y0
        })
        .sum()
}

/// Even-odd point-in-ring test.
fn contains(ring: &[Raw], p: Raw) -> bool {
    let (py, px) = (f64::from(p.0), f64::from(p.1));
    let mut inside = false;
    for w in ring.windows(2) {
        let (y0, x0) = (f64::from(w[0].0), f64::from(w[0].1));
        let (y1, x1) = (f64::from(w[1].0), f64::from(w[1].1));
        if (y0 > py) != (y1 > py) && px < (x1 - x0) * (py - y0) / (y1 - y0) + x0 {
            inside = !inside;
        }
    }
    inside
}

fn to_lonlat(cell: &CellFile, pts: &[Raw]) -> Vec<LonLat> {
    pts.iter()
        .map(|&(y, x)| {
            let (lat, lon) = cell.to_lat_lon(y, x);
            LonLat { lon, lat }
        })
        .collect()
}

/// Builds the geometry of one feature of a cell.
pub fn feature_geometry(cell: &CellFile, f: &FeatureRecord) -> Result<Geometry, GeometryError> {
    match f.prim {
        FeaturePrimitive::Point => {
            let Some(p) = f.spatial.first() else {
                return Ok(Geometry::None);
            };
            let v = cell
                .vectors
                .get(&p.name)
                .ok_or(GeometryError::MissingVector(p.name))?;
            if !matches!(
                v.key.kind(),
                VectorKind::IsolatedNode | VectorKind::ConnectedNode
            ) {
                return Err(GeometryError::WrongVectorKind(p.name));
            }
            if !v.coords_3d.is_empty() {
                let mut s = Vec::new();
                for sp in &f.spatial {
                    let v = cell
                        .vectors
                        .get(&sp.name)
                        .ok_or(GeometryError::MissingVector(sp.name))?;
                    for &(y, x, z) in &v.coords_3d {
                        let (lat, lon) = cell.to_lat_lon(y, x);
                        s.push(Sounding {
                            pos: LonLat { lon, lat },
                            depth: cell.to_depth(z),
                        });
                    }
                }
                return Ok(Geometry::Soundings(s));
            }
            let (y, x) = node_coord(cell, p.name)?;
            let (lat, lon) = cell.to_lat_lon(y, x);
            Ok(Geometry::Point(LonLat { lon, lat }))
        }
        FeaturePrimitive::Line => {
            let edges = f
                .spatial
                .iter()
                .map(|p| edge_points(cell, p.name, p.ornt == 2))
                .collect::<Result<Vec<_>, _>>()?;
            if edges.is_empty() {
                return Ok(Geometry::None);
            }
            Ok(Geometry::Lines(
                chain(edges).iter().map(|l| to_lonlat(cell, l)).collect(),
            ))
        }
        FeaturePrimitive::Area => {
            let mut outer = Vec::new();
            let mut inner = Vec::new();
            for p in &f.spatial {
                let e = edge_points(cell, p.name, p.ornt == 2)?;
                if p.usag == 2 {
                    inner.push(e);
                } else {
                    outer.push(e);
                }
            }
            if outer.is_empty() {
                return Ok(Geometry::None);
            }
            let bad = GeometryError::OpenRing { rcid: f.rcid };
            let outer = rings(outer).ok_or_else(|| bad.clone())?;
            let inner = rings(inner).ok_or(bad)?;
            let mut polys: Vec<(Vec<Raw>, Vec<Vec<Raw>>)> =
                outer.into_iter().map(|r| (r, Vec::new())).collect();
            for hole in inner {
                // A hole belongs to the smallest exterior ring that contains it.
                let owner = polys
                    .iter()
                    .enumerate()
                    .filter(|(_, (ext, _))| contains(ext, hole[0]))
                    .min_by(|a, b| {
                        signed_area2(&a.1.0)
                            .abs()
                            .total_cmp(&signed_area2(&b.1.0).abs())
                    })
                    .map(|(i, _)| i)
                    .unwrap_or(0);
                polys[owner].1.push(hole);
            }
            Ok(Geometry::Area(
                polys
                    .iter()
                    .map(|(ext, holes)| Polygon {
                        exterior: to_lonlat(cell, ext),
                        holes: holes.iter().map(|h| to_lonlat(cell, h)).collect(),
                    })
                    .collect(),
            ))
        }
        FeaturePrimitive::None | FeaturePrimitive::Other(_) => Ok(Geometry::None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rings_close_from_edges_in_any_order_and_direction() {
        // Square split into three edges, listed out of order, one reversed.
        let a = vec![(0, 0), (0, 10)];
        let b = vec![(10, 10), (0, 10)]; // reversed
        let c = vec![(10, 10), (10, 0), (0, 0)];
        let r = rings(vec![a, c, b]).expect("closes");
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].first(), r[0].last());
        assert_eq!(r[0].len(), 5);
        assert!((signed_area2(&r[0]).abs() - 200.0).abs() < 1e-9);
    }

    #[test]
    fn open_rings_are_refused() {
        assert!(rings(vec![vec![(0, 0), (0, 10)], vec![(0, 10), (5, 5)]]).is_none());
    }

    #[test]
    fn lines_split_where_edges_do_not_meet() {
        let parts = chain(vec![
            vec![(0, 0), (1, 1)],
            vec![(1, 1), (2, 2)],
            vec![(5, 5), (6, 6)],
        ]);
        assert_eq!(
            parts,
            vec![vec![(0, 0), (1, 1), (2, 2)], vec![(5, 5), (6, 6)]]
        );
    }

    #[test]
    fn point_in_ring() {
        let sq = [(0, 0), (0, 10), (10, 10), (10, 0), (0, 0)];
        assert!(contains(&sq, (5, 5)));
        assert!(!contains(&sq, (15, 5)));
    }
}
