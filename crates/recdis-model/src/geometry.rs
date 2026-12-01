//! Feature geometry shared by every chart product (S-57 now, S-101 later).

/// A position in degrees, longitude first (x, y) as GIS tools print it.
///
/// Geometry uses this plain pair rather than [`crate::Position`] because a
/// chart holds millions of vertices, all checked once when the cell is read.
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

/// A latitude and longitude box.
///
/// Boxes built by [`BBox::new`] and from points have `west <= east`. A box
/// read from a chart catalogue may have `west > east` when it crosses the
/// antimeridian; [`BBox::split_antimeridian`] turns it into two plain boxes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BBox {
    /// Southern edge, degrees.
    pub south: f64,
    /// Western edge, degrees.
    pub west: f64,
    /// Northern edge, degrees.
    pub north: f64,
    /// Eastern edge, degrees.
    pub east: f64,
}

impl BBox {
    /// Builds a box, swapping edges given in the wrong order.
    pub fn new(south: f64, west: f64, north: f64, east: f64) -> Self {
        Self {
            south: south.min(north),
            west: west.min(east),
            north: south.max(north),
            east: west.max(east),
        }
    }

    /// The smallest box holding every point, or `None` for no points.
    pub fn of_points<'a>(points: impl IntoIterator<Item = &'a LonLat>) -> Option<Self> {
        let mut it = points.into_iter();
        let first = it.next()?;
        let mut b = Self {
            south: first.lat,
            west: first.lon,
            north: first.lat,
            east: first.lon,
        };
        for p in it {
            b.south = b.south.min(p.lat);
            b.north = b.north.max(p.lat);
            b.west = b.west.min(p.lon);
            b.east = b.east.max(p.lon);
        }
        Some(b)
    }

    /// True when the box crosses the antimeridian (`west > east`).
    pub fn crosses_antimeridian(&self) -> bool {
        self.west > self.east
    }

    /// One plain box, or two when the box crosses the antimeridian (the
    /// part east of 180 W first, then the part west of 180 E).
    pub fn split_antimeridian(self) -> Vec<Self> {
        if self.crosses_antimeridian() {
            vec![
                Self {
                    east: 180.0,
                    ..self
                },
                Self {
                    west: -180.0,
                    ..self
                },
            ]
        } else {
            vec![self]
        }
    }

    /// The smallest box holding both.
    pub fn union(self, o: Self) -> Self {
        Self {
            south: self.south.min(o.south),
            west: self.west.min(o.west),
            north: self.north.max(o.north),
            east: self.east.max(o.east),
        }
    }

    /// True when the boxes overlap or touch.
    pub fn intersects(&self, o: &Self) -> bool {
        self.south <= o.north && o.south <= self.north && self.west <= o.east && o.west <= self.east
    }

    /// True when the point is inside or on the edge.
    pub fn contains(&self, p: LonLat) -> bool {
        (self.south..=self.north).contains(&p.lat) && (self.west..=self.east).contains(&p.lon)
    }
}

impl Geometry {
    /// The bounding box, or `None` for a feature without geometry.
    pub fn bbox(&self) -> Option<BBox> {
        match self {
            Self::None => None,
            Self::Point(p) => BBox::of_points([p]),
            Self::Soundings(s) => BBox::of_points(s.iter().map(|s| &s.pos)),
            Self::Lines(l) => BBox::of_points(l.iter().flatten()),
            Self::Area(p) => BBox::of_points(p.iter().flat_map(|p| p.exterior.iter())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bbox_of_lines_and_intersection() {
        let g = Geometry::Lines(vec![
            vec![
                LonLat { lon: 1.0, lat: 2.0 },
                LonLat {
                    lon: 3.0,
                    lat: -1.0,
                },
            ],
            vec![LonLat {
                lon: -2.0,
                lat: 0.0,
            }],
        ]);
        let b = g.bbox().expect("has points");
        assert_eq!(b, BBox::new(-1.0, -2.0, 2.0, 3.0));
        assert!(b.intersects(&BBox::new(2.0, 3.0, 5.0, 5.0)));
        assert!(!b.intersects(&BBox::new(2.1, 3.0, 5.0, 5.0)));
        assert!(b.contains(LonLat { lon: 0.0, lat: 0.0 }));
        assert_eq!(Geometry::None.bbox(), None);
    }

    #[test]
    fn antimeridian_boxes_split_in_two() {
        let b = BBox {
            south: -20.0,
            west: 178.0,
            north: -15.0,
            east: -179.0,
        };
        let parts = b.split_antimeridian();
        assert_eq!(parts.len(), 2);
        assert!(parts[0].intersects(&BBox::new(-18.0, 179.0, -17.0, 179.5)));
        assert!(parts[1].intersects(&BBox::new(-18.0, -179.5, -17.0, -179.2)));
        assert_eq!(BBox::new(0.0, 0.0, 1.0, 1.0).split_antimeridian().len(), 1);
    }
}
