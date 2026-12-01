//! Scenario files (TOML): own ship, AIS targets and faults.

use std::fmt;

use serde::Deserialize;

/// A whole scenario.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    /// Name shown in logs.
    pub name: String,
    /// UTC start time, `YYYY-MM-DDTHH:MM:SSZ`.
    pub start: String,
    /// Own-ship sentences per second.
    #[serde(default = "one")]
    pub rate_hz: f64,
    /// Own ship.
    pub own_ship: OwnShip,
    /// AIS targets.
    #[serde(default)]
    pub target: Vec<Target>,
    /// Faults to inject.
    #[serde(default)]
    pub fault: Vec<Fault>,
}

fn one() -> f64 {
    1.0
}

fn ten() -> f64 {
    10.0
}

/// Own ship: a route followed at a constant speed.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnShip {
    /// Waypoints as `[latitude, longitude]` in degrees.
    pub route: Vec<[f64; 2]>,
    /// Speed through the water and over ground, knots.
    pub speed_kn: f64,
    /// Sail the route again from the start when it ends.
    #[serde(default)]
    pub loop_route: bool,
    /// Depth below the transducer in metres; no DPT sentence if absent.
    pub depth_m: Option<f64>,
}

/// An AIS target on its own route.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    /// MMSI.
    pub mmsi: u32,
    /// Waypoints as `[latitude, longitude]`.
    pub route: Vec<[f64; 2]>,
    /// Speed in knots.
    pub speed_kn: f64,
    /// Sail the route again when it ends.
    #[serde(default)]
    pub loop_route: bool,
    /// Seconds between position reports.
    #[serde(default = "ten")]
    pub report_s: f64,
}

/// A fault that starts at a time and lasts a while.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fault {
    /// What goes wrong.
    pub kind: FaultKind,
    /// Seconds after the start.
    pub at_s: f64,
    /// How long it lasts, seconds.
    pub duration_s: f64,
    /// Size of a position jump, metres (north).
    #[serde(default)]
    pub metres: f64,
}

/// The faults the simulator can inject. Each one should raise an alert
/// once Phase 3 monitors the inputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaultKind {
    /// Position sentences stop (GGA, RMC, VTG, ZDA).
    GpsLoss,
    /// Position sentences continue but say the fix is invalid.
    InvalidFix,
    /// The reported position jumps `metres` north, then returns.
    PositionJump,
    /// Every sentence has a wrong checksum.
    BadChecksum,
    /// The heading stops changing.
    FrozenHeading,
    /// Depth sentences stop.
    DepthLoss,
}

impl fmt::Display for FaultKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::GpsLoss => "gps_loss",
            Self::InvalidFix => "invalid_fix",
            Self::PositionJump => "position_jump",
            Self::BadChecksum => "bad_checksum",
            Self::FrozenHeading => "frozen_heading",
            Self::DepthLoss => "depth_loss",
        })
    }
}

fn check_route(what: &str, route: &[[f64; 2]], speed: f64) -> Result<(), String> {
    if route.is_empty() {
        return Err(format!("{what}: the route has no waypoints"));
    }
    for [lat, lon] in route {
        if !(-85.0..=85.0).contains(lat) || !(-180.0..=180.0).contains(lon) {
            return Err(format!("{what}: waypoint [{lat}, {lon}] is out of range"));
        }
    }
    if !(0.0..=60.0).contains(&speed) {
        return Err(format!("{what}: speed {speed} kn is out of range"));
    }
    Ok(())
}

impl Scenario {
    /// Reads and checks a scenario.
    pub fn parse(text: &str) -> Result<Self, String> {
        let s: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        crate::time::parse_utc(&s.start).ok_or("start is not YYYY-MM-DDTHH:MM:SSZ")?;
        if !(0.1..=50.0).contains(&s.rate_hz) {
            return Err(format!("rate_hz {} is out of range 0.1 to 50", s.rate_hz));
        }
        check_route("own_ship", &s.own_ship.route, s.own_ship.speed_kn)?;
        for t in &s.target {
            check_route(&format!("target {}", t.mmsi), &t.route, t.speed_kn)?;
            if t.mmsi == 0 || t.mmsi > 999_999_999 {
                return Err(format!("target MMSI {} is not 9 digits", t.mmsi));
            }
            if t.report_s < 1.0 {
                return Err(format!("target {}: report_s below 1 s", t.mmsi));
            }
        }
        for f in &s.fault {
            if f.at_s < 0.0 || f.duration_s <= 0.0 {
                return Err(format!(
                    "fault {}: at_s and duration_s must be positive",
                    f.kind
                ));
            }
        }
        Ok(s)
    }
}
