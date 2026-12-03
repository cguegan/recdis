//! Route exchange in RTZ, the IEC 61174 route format (RTZ 1.0 and 1.1).
//!
//! Reads and writes the parts of RTZ a route needs: route name, waypoint
//! names and positions, turn radius, and for each leg its geometry
//! (loxodrome or orthodrome) and port and starboard cross-track limits.
//! A waypoint's leg element describes the leg arriving at it. Values
//! missing on a waypoint come from the `defaultWaypoint`. Distances in
//! RTZ are nautical miles. Schedules and extensions are not read.

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};
use recdis_model::geometry::LonLat;

use crate::geodesy::{LegKind, METRES_PER_NM};
use crate::route::{Route, Waypoint};

/// Why an RTZ file could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RtzError(pub String);

impl std::fmt::Display for RtzError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "RTZ: {}", self.0)
    }
}

impl std::error::Error for RtzError {}

fn err(why: impl Into<String>) -> RtzError {
    RtzError(why.into())
}

/// Values a waypoint may leave to the default waypoint.
#[derive(Debug, Clone, Copy, Default)]
struct Optional {
    radius: Option<f64>,
    port: Option<f64>,
    starboard: Option<f64>,
    kind: Option<LegKind>,
}

impl Optional {
    fn or(self, d: Self) -> Self {
        Self {
            radius: self.radius.or(d.radius),
            port: self.port.or(d.port),
            starboard: self.starboard.or(d.starboard),
            kind: self.kind.or(d.kind),
        }
    }
}

fn attr(e: &BytesStart<'_>, name: &str) -> Result<Option<String>, RtzError> {
    for a in e.attributes() {
        let a = a.map_err(|e| err(e.to_string()))?;
        if a.key.local_name().as_ref() == name {
            return a
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .map(|v| Some(v.into_owned()))
                .map_err(|e| err(e.to_string()));
        }
    }
    Ok(None)
}

fn number(e: &BytesStart<'_>, name: &str) -> Result<Option<f64>, RtzError> {
    attr(e, name)?
        .map(|v| {
            v.trim()
                .parse::<f64>()
                .ok()
                .filter(|x| x.is_finite())
                .ok_or_else(|| err(format!("{name}=\"{v}\" is not a number")))
        })
        .transpose()
}

fn leg_values(e: &BytesStart<'_>, into: &mut Optional) -> Result<(), RtzError> {
    into.port = number(e, "portsideXTD")?.or(into.port);
    into.starboard = number(e, "starboardXTD")?.or(into.starboard);
    if let Some(g) = attr(e, "geometryType")? {
        into.kind = Some(match g.as_str() {
            "Orthodrome" => LegKind::Geodesic,
            "Loxodrome" => LegKind::Rhumb,
            other => return Err(err(format!("unknown leg geometry \"{other}\""))),
        });
    }
    Ok(())
}

/// A waypoint while it is being read.
#[derive(Default)]
struct Partial {
    name: String,
    pos: Option<LonLat>,
    values: Optional,
}

/// Reads an RTZ document.
pub fn read(text: &str) -> Result<Route, RtzError> {
    let mut reader = Reader::from_str(text);
    let mut route = Route::default();
    let mut default = Optional::default();
    let mut in_default = false;
    let mut current: Option<Partial> = None;
    let mut partials: Vec<Partial> = Vec::new();
    let mut saw_route = false;
    loop {
        let event = reader.read_event().map_err(|e| err(e.to_string()))?;
        let (start, empty) = match &event {
            Event::Start(e) => (Some(e.clone()), false),
            Event::Empty(e) => (Some(e.clone()), true),
            Event::End(e) => {
                match e.local_name().as_ref() {
                    "waypoint" => partials.extend(current.take()),
                    "defaultWaypoint" => in_default = false,
                    _ => {}
                }
                continue;
            }
            Event::Eof => break,
            _ => continue,
        };
        let Some(e) = start else { continue };
        match e.local_name().as_ref() {
            "route" => saw_route = true,
            "routeInfo" => route.name = attr(&e, "routeName")?.unwrap_or_default(),
            "defaultWaypoint" => {
                default.radius = number(&e, "radius")?;
                in_default = !empty;
            }
            "waypoint" => {
                let p = Partial {
                    name: attr(&e, "name")?.unwrap_or_default(),
                    values: Optional {
                        radius: number(&e, "radius")?,
                        ..Optional::default()
                    },
                    pos: None,
                };
                if empty {
                    partials.push(p);
                } else {
                    current = Some(p);
                }
            }
            "position" => {
                if let Some(p) = &mut current {
                    let lat = number(&e, "lat")?.ok_or_else(|| err("a position has no lat"))?;
                    let lon = number(&e, "lon")?.ok_or_else(|| err("a position has no lon"))?;
                    if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
                        return Err(err(format!("position {lat}, {lon} is out of range")));
                    }
                    p.pos = Some(LonLat { lon, lat });
                }
            }
            "leg" => {
                if let Some(p) = &mut current {
                    leg_values(&e, &mut p.values)?;
                } else if in_default {
                    leg_values(&e, &mut default)?;
                }
            }
            _ => {}
        }
    }
    if !saw_route {
        return Err(err("no route element"));
    }
    for (i, p) in partials.into_iter().enumerate() {
        let pos = p
            .pos
            .ok_or_else(|| err(format!("waypoint {} has no position", i + 1)))?;
        let v = p.values.or(default);
        let mut w = Waypoint::new(p.name, pos);
        w.leg = v.kind.unwrap_or_default();
        if let Some(x) = v.port {
            w.xtd_port = x * METRES_PER_NM;
        }
        if let Some(x) = v.starboard {
            w.xtd_starboard = x * METRES_PER_NM;
        }
        w.turn_radius = v.radius.unwrap_or(0.0) * METRES_PER_NM;
        route.waypoints.push(w);
    }
    Ok(route)
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Writes a route as an RTZ 1.1 document.
pub fn write(route: &Route) -> String {
    let nm = |m: f64| format!("{:.3}", m / METRES_PER_NM);
    let mut out = String::new();
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str("<route xmlns=\"http://www.cirm.org/RTZ/1/1\" version=\"1.1\">\n");
    out.push_str(&format!(
        "  <routeInfo routeName=\"{}\"/>\n",
        escape(&route.name)
    ));
    out.push_str("  <waypoints>\n");
    for (i, w) in route.waypoints.iter().enumerate() {
        out.push_str(&format!(
            "    <waypoint id=\"{}\" name=\"{}\" radius=\"{}\">\n",
            i + 1,
            escape(&w.name),
            nm(w.turn_radius)
        ));
        out.push_str(&format!(
            "      <position lat=\"{:.8}\" lon=\"{:.8}\"/>\n",
            w.pos.lat, w.pos.lon
        ));
        if i > 0 {
            let geometry = match w.leg {
                LegKind::Rhumb => "Loxodrome",
                LegKind::Geodesic => "Orthodrome",
            };
            out.push_str(&format!(
                "      <leg portsideXTD=\"{}\" starboardXTD=\"{}\" geometryType=\"{geometry}\"/>\n",
                nm(w.xtd_port),
                nm(w.xtd_starboard)
            ));
        }
        out.push_str("    </waypoint>\n");
    }
    out.push_str("  </waypoints>\n</route>\n");
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// A route in the style of the RTZ examples in IEC 61174 Annex S:
    /// defaults for the legs, one waypoint overriding them.
    const SAMPLE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<route xmlns="http://www.cirm.org/RTZ/1/0" version="1.0">
  <routeInfo routeName="Antibes &amp; back"/>
  <waypoints>
    <defaultWaypoint radius="0.3">
      <leg starboardXTD="0.1" portsideXTD="0.2"/>
    </defaultWaypoint>
    <waypoint id="1" name="Port Vauban">
      <position lat="43.5850" lon="7.1290"/>
    </waypoint>
    <waypoint id="2" name="Cap d'Antibes" radius="0.5">
      <position lat="43.5400" lon="7.1500"/>
      <leg geometryType="Orthodrome" starboardXTD="0.25"/>
    </waypoint>
    <waypoint id="3">
      <position lat="43.4500" lon="7.3000"/>
    </waypoint>
  </waypoints>
</route>"#;

    #[test]
    fn reads_rtz_with_defaults() {
        let r = read(SAMPLE).unwrap();
        assert_eq!(r.name, "Antibes & back");
        assert_eq!(r.waypoints.len(), 3);
        let w = &r.waypoints[1];
        assert_eq!(w.name, "Cap d'Antibes");
        assert_eq!(w.leg, LegKind::Geodesic);
        assert!((w.xtd_starboard - 0.25 * 1852.0).abs() < 1e-9);
        assert!((w.xtd_port - 0.2 * 1852.0).abs() < 1e-9);
        assert!((w.turn_radius - 0.5 * 1852.0).abs() < 1e-9);
        let w = &r.waypoints[2];
        assert_eq!(w.leg, LegKind::Rhumb);
        assert!((w.turn_radius - 0.3 * 1852.0).abs() < 1e-9);
        assert!((w.pos.lon - 7.3).abs() < 1e-12);
    }

    #[test]
    fn writes_and_reads_back() {
        let r = read(SAMPLE).unwrap();
        let again = read(&write(&r)).unwrap();
        assert_eq!(again.name, r.name);
        assert_eq!(again.waypoints.len(), 3);
        for (a, b) in r.waypoints.iter().zip(&again.waypoints).skip(1) {
            assert_eq!(a.name, b.name);
            assert_eq!(a.leg, b.leg);
            assert!((a.pos.lat - b.pos.lat).abs() < 1e-8);
            assert!((a.xtd_port - b.xtd_port).abs() < 1.0);
            assert!((a.xtd_starboard - b.xtd_starboard).abs() < 1.0);
            assert!((a.turn_radius - b.turn_radius).abs() < 1.0);
        }
    }

    #[test]
    fn refuses_bad_files() {
        assert!(read("<notaroute/>").is_err());
        assert!(
            read("<route><waypoints><waypoint id=\"1\"></waypoint></waypoints></route>").is_err()
        );
        assert!(
            read("<route><waypoints><waypoint><position lat=\"95\" lon=\"0\"/></waypoint></waypoints></route>")
                .is_err()
        );
        assert!(read("<route><waypoints><waypoint><position lat=\"x\" lon=\"0\"/></waypoint></waypoints></route>").is_err());
    }
}
