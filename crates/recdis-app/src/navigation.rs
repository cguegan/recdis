//! Navigation: the own ship from the sensors, route monitoring and the
//! alert list.
//!
//! The Sensors menu listens for NMEA 0183 on a UDP port or reads it from
//! a TCP server (a Signal K server's NMEA 0183 output, a multiplexer, or
//! `recdis-sim`). The own ship is drawn on the chart with its heading
//! line, its course and speed vector (six minutes, a tick each minute)
//! and its past track; AIS targets with their course vectors. The
//! navigation panel shows position, COG, SOG, heading and depth, the
//! monitored route (active leg, cross-track distance against the limit,
//! distance, bearing and time to the waypoint, time to the end), and the
//! alert list with silence and acknowledge. While a position is known,
//! the water ahead is checked against the charts every few seconds.

use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Instant;

use eframe::egui;
use recdis_alerts::{AlertManager, Priority, State};
use recdis_model::LonLat;
use recdis_monitor::{Monitor, MonitorSettings, Status, look_ahead, raise_alerts};
use recdis_render::View;
use recdis_route::check::{CheckSettings, Finding};
use recdis_route::geodesy;
use recdis_route::{METRES_PER_NM, Route};
use recdis_sensors::fix::{Sensors, dead_reckon};
use recdis_sensors::net::{self, Input, InputEvent};

use crate::chart_view::ChartView;
use crate::format;

/// Own ship colour: S-52 SHIPS (black) would vanish at night; this
/// follows the usual ECDIS look of a dark outline with an orange vector.
const SHIP: egui::Color32 = egui::Color32::from_rgb(0x10, 0x10, 0x10);
const VECTOR: egui::Color32 = egui::Color32::from_rgb(0xd0, 0x50, 0x00);
const AIS: egui::Color32 = egui::Color32::from_rgb(0x20, 0x60, 0x20);
const ALARM: egui::Color32 = egui::Color32::from_rgb(0xe0, 0x20, 0x20);
const WARNING: egui::Color32 = egui::Color32::from_rgb(0xe0, 0x80, 0x00);
const CAUTION: egui::Color32 = egui::Color32::from_rgb(0xc0, 0xa0, 0x00);
/// Vector length, minutes.
const VECTOR_MIN: f64 = 6.0;
/// How often the water ahead is checked, seconds.
const LOOK_AHEAD_EVERY: f64 = 5.0;
/// Past track: a point when the ship has moved this far, metres.
const TRACK_STEP_M: f64 = 20.0;
const TRACK_POINTS: usize = 3000;

fn priority_colour(p: Priority) -> egui::Color32 {
    match p {
        Priority::Alarm => ALARM,
        Priority::Warning => WARNING,
        Priority::Caution => CAUTION,
    }
}

/// The navigation state.
pub struct Navigation {
    sensors: Sensors,
    input: Option<Input>,
    tx: Sender<InputEvent>,
    rx: Receiver<InputEvent>,
    input_status: String,
    clock: Instant,
    monitor: Option<Monitor>,
    status: Option<Status>,
    alerts: AlertManager,
    ahead: Option<Vec<Finding>>,
    ahead_rx: Option<Receiver<Vec<Finding>>>,
    last_ahead: f64,
    track: VecDeque<LonLat>,
    /// Keep the own ship in the middle of the chart.
    pub follow: bool,
    panel: bool,
    udp_port: String,
    tcp_addr: String,
    settings: MonitorSettings,
}

impl Navigation {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            sensors: Sensors::default(),
            input: None,
            tx,
            rx,
            input_status: "No sensor input: Sensors > Listen on UDP or Connect to TCP.".into(),
            clock: Instant::now(),
            monitor: None,
            status: None,
            alerts: AlertManager::default(),
            ahead: None,
            ahead_rx: None,
            last_ahead: f64::NEG_INFINITY,
            track: VecDeque::new(),
            follow: false,
            panel: false,
            udp_port: "10110".into(),
            tcp_addr: "localhost:10110".into(),
            settings: MonitorSettings::default(),
        }
    }

    fn now(&self) -> f64 {
        self.clock.elapsed().as_secs_f64()
    }

    /// Listens for NMEA on a UDP port.
    pub fn listen_udp(&mut self, port: u16) {
        self.input = None;
        match net::udp(port, self.tx.clone()) {
            Ok(i) => {
                self.input = Some(i);
                self.panel = true;
            }
            Err(e) => self.input_status = format!("UDP port {port}: {e}"),
        }
    }

    /// Reads NMEA from a TCP server.
    pub fn connect_tcp(&mut self, addr: &str) {
        self.input = None;
        self.input = Some(net::tcp(addr, self.tx.clone()));
        self.panel = true;
    }

    /// Starts monitoring a route.
    pub fn monitor(&mut self, route: Route) {
        self.monitor = Some(Monitor::new(route, self.settings));
        self.status = None;
        self.panel = true;
    }

    /// The "Sensors" menu.
    pub fn menu_ui(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("Sensors", |ui| {
            ui.horizontal(|ui| {
                ui.label("UDP port");
                ui.add_sized([60.0, 18.0], egui::TextEdit::singleline(&mut self.udp_port));
                if ui.button("Listen").clicked() {
                    match self.udp_port.trim().parse() {
                        Ok(p) => self.listen_udp(p),
                        Err(_) => self.input_status = "A UDP port is a number.".into(),
                    }
                    ui.close();
                }
            });
            ui.horizontal(|ui| {
                ui.label("TCP");
                ui.add_sized(
                    [140.0, 18.0],
                    egui::TextEdit::singleline(&mut self.tcp_addr),
                );
                if ui.button("Connect").clicked() {
                    let a = self.tcp_addr.trim().to_string();
                    self.connect_tcp(&a);
                    ui.close();
                }
            });
            if ui
                .add_enabled(self.input.is_some(), egui::Button::new("Disconnect"))
                .clicked()
            {
                self.input = None;
                self.input_status = "Disconnected.".into();
                ui.close();
            }
            ui.separator();
            ui.checkbox(&mut self.panel, "Navigation panel");
            ui.checkbox(&mut self.follow, "Follow own ship");
            if ui.button("Clear track").clicked() {
                self.track.clear();
                ui.close();
            }
        });
    }

    /// Reads the sensors, updates monitoring, look-ahead and alerts.
    pub fn poll(&mut self, ctx: &egui::Context, chart: &ChartView) {
        let now = self.now();
        while let Ok(e) = self.rx.try_recv() {
            match e {
                InputEvent::Line(l) => self.sensors.feed(&l, now),
                InputEvent::Status(s) => self.input_status = s,
            }
        }
        self.sensors.expire(now);
        let pos = self.sensors.current_position(now);
        if let Some(p) = pos
            && self
                .track
                .back()
                .is_none_or(|q| recdis_sensors::fix::distance_m(*q, p) >= TRACK_STEP_M)
        {
            self.track.push_back(p);
            if self.track.len() > TRACK_POINTS {
                self.track.pop_front();
            }
        }
        let sog = self.sensors.sog.map(|s| s.value);
        let cog = self.sensors.cog.map(|c| c.value);
        self.status = match (&mut self.monitor, pos) {
            (Some(m), Some(p)) => m.update(p, sog),
            _ => None,
        };
        // Look-ahead, on a thread.
        if let Some(rx) = &self.ahead_rx
            && let Ok(f) = rx.try_recv()
        {
            self.ahead = Some(f);
            self.ahead_rx = None;
        }
        if pos.is_none() {
            self.ahead = None;
        }
        if let (Some(p), Some(c), None) = (pos, cog, &self.ahead_rx)
            && now - self.last_ahead >= LOOK_AHEAD_EVERY
            && let Some(store) = chart.store()
        {
            self.last_ahead = now;
            let (safety_contour, safety_depth) = chart.safety();
            let check = CheckSettings {
                safety_contour,
                safety_depth,
            };
            let settings = self.settings;
            let s = sog.unwrap_or(0.0);
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let length = s * METRES_PER_NM / 60.0 * settings.look_ahead_min;
                let reach = (length.max(0.1 * METRES_PER_NM) + 500.0) / 111_000.0;
                let k = p.lat.to_radians().cos().max(0.05);
                let bbox = recdis_model::geometry::BBox {
                    south: p.lat - reach,
                    north: p.lat + reach,
                    west: p.lon - reach / k,
                    east: p.lon + reach / k,
                };
                let cells: Vec<_> = store
                    .cells_in(bbox)
                    .iter()
                    .filter_map(|c| store.load(&c.name).ok())
                    .collect();
                let refs: Vec<&recdis_model::Dataset> = cells.iter().map(AsRef::as_ref).collect();
                let _ = tx.send(look_ahead(p, c, s, &settings, &check, &refs));
            });
            self.ahead_rx = Some(rx);
        }
        let integrity = if self.input.is_some() {
            self.sensors.integrity(now)
        } else {
            Vec::new()
        };
        raise_alerts(
            &mut self.alerts,
            self.status.as_ref(),
            self.ahead.as_deref(),
            &integrity,
            now,
        );
        if self.input.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    /// Before the chart takes its input: follows the own ship.
    pub fn before_chart(&self, chart: &mut ChartView) {
        if self.follow
            && let Some(p) = self.sensors.current_position(self.now())
            && let Some((_, v)) = chart.frame()
        {
            chart.go_to(p, v.scale);
        }
    }

    /// The highest alert, for the status bar.
    pub fn status_ui(&self, ui: &mut egui::Ui) {
        if let Some(a) = self.alerts.list().first() {
            let flash = a.state == State::ActiveUnacknowledged && (self.now() * 2.0).fract() < 0.5;
            let c = priority_colour(a.priority);
            let text = egui::RichText::new(format!("{:?}: {}", a.priority, a.text)).strong();
            if flash {
                ui.label(text.background_color(c).color(egui::Color32::WHITE));
            } else {
                ui.colored_label(c, text);
            }
            ui.separator();
        }
    }

    /// The navigation panel.
    pub fn panel_ui(&mut self, ui: &mut egui::Ui) {
        if !self.panel {
            return;
        }
        egui::Panel::left("navigation")
            .resizable(true)
            .default_size(300.0)
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| self.panel_contents(ui));
            });
    }

    fn panel_contents(&mut self, ui: &mut egui::Ui) {
        let now = self.now();
        ui.heading("Own ship");
        ui.small(&self.input_status);
        let s = &self.sensors;
        let pos = s.current_position(now);
        egui::Grid::new("ownship").num_columns(2).show(ui, |ui| {
            ui.label("Position");
            match pos {
                Some(p) => ui.monospace(format!("{}\n{}", format::lat(p.lat), format::lon(p.lon))),
                None => ui.colored_label(WARNING, "no position"),
            };
            ui.end_row();
            let value = |v: Option<recdis_sensors::fix::Timed<f64>>, f: &dyn Fn(f64) -> String| {
                v.map_or_else(|| "—".to_string(), |t| f(t.value))
            };
            ui.label("COG");
            ui.monospace(value(s.cog, &|v| format!("{v:05.1}°")));
            ui.end_row();
            ui.label("SOG");
            ui.monospace(value(s.sog, &|v| format!("{v:.1} kn")));
            ui.end_row();
            ui.label("Heading");
            ui.monospace(value(s.heading, &|v| format!("{v:05.1}°")));
            ui.end_row();
            ui.label("Depth");
            ui.monospace(value(s.depth, &|v| format!("{v:.1} m")));
            ui.end_row();
            ui.label("Sentences");
            ui.monospace(format!("{} ({} bad)", s.sentences, s.bad_checksums));
            ui.end_row();
            ui.label("AIS targets");
            ui.monospace(format!("{}", s.targets.len()));
            ui.end_row();
        });
        ui.checkbox(&mut self.follow, "Follow own ship");
        ui.separator();
        ui.heading("Route monitoring");
        let mut stop = false;
        match (&self.monitor, &self.status) {
            (None, _) => {
                ui.small("No route monitored: Monitor in the route panel.");
            }
            (Some(m), None) => {
                ui.label(format!("{}: waiting for a position", m.route.name));
                stop = ui.button("Stop monitoring").clicked();
            }
            (Some(m), Some(st)) => {
                ui.label(egui::RichText::new(&m.route.name).strong());
                egui::Grid::new("monitor").num_columns(2).show(ui, |ui| {
                    ui.label("Leg");
                    ui.label(format!("{}: {} → {}", st.leg + 1, st.from, st.to));
                    ui.end_row();
                    ui.label("Track");
                    ui.monospace(format!("{:05.1}°", st.track));
                    ui.end_row();
                    ui.label("XTD");
                    let side = if st.xtd >= 0.0 { "S" } else { "P" };
                    let text = format!(
                        "{:.2} NM {side}  (limit {:.2})",
                        st.xtd.abs() / METRES_PER_NM,
                        st.xtd_limit / METRES_PER_NM
                    );
                    if st.off_track {
                        ui.colored_label(WARNING, text);
                    } else {
                        ui.monospace(text);
                    }
                    ui.end_row();
                    ui.label("To waypoint");
                    ui.monospace(format!(
                        "{:.2} NM  {:05.1}°  {}",
                        st.dtw / METRES_PER_NM,
                        st.btw,
                        st.ttg.map_or_else(|| "—".into(), hms)
                    ));
                    ui.end_row();
                    if let Some(c) = st.next_course {
                        ui.label("Next course");
                        ui.monospace(format!("{c:05.1}°"));
                        ui.end_row();
                    }
                    ui.label("To the end");
                    ui.monospace(format!(
                        "{:.2} NM  {}",
                        st.remaining / METRES_PER_NM,
                        st.ttg_end.map_or_else(|| "—".into(), hms)
                    ));
                    ui.end_row();
                });
                if st.arrived {
                    ui.colored_label(WARNING, "End of route reached.");
                }
                stop = ui.button("Stop monitoring").clicked();
            }
        }
        if stop {
            self.monitor = None;
            self.status = None;
        }
        ui.separator();
        ui.horizontal(|ui| {
            ui.heading("Alerts");
            if ui
                .add_enabled(self.alerts.sounding(), egui::Button::new("🔇 Silence"))
                .clicked()
            {
                self.alerts.silence();
            }
        });
        let list: Vec<(String, Priority, String, State)> = self
            .alerts
            .list()
            .iter()
            .map(|a| (a.id.clone(), a.priority, a.text.clone(), a.state))
            .collect();
        if list.is_empty() {
            ui.small("No alerts.");
        }
        for (id, p, text, state) in list {
            ui.horizontal_wrapped(|ui| {
                let c = priority_colour(p);
                let label = match state {
                    State::ActiveUnacknowledged | State::ActiveSilenced => {
                        egui::RichText::new(format!("{p:?}")).strong().color(c)
                    }
                    State::RectifiedUnacknowledged => {
                        egui::RichText::new(format!("{p:?} (cleared)")).color(c)
                    }
                    _ => egui::RichText::new(format!("{p:?} (ack)")).color(c),
                };
                ui.label(label);
                ui.label(&text);
                let needs_ack = matches!(
                    state,
                    State::ActiveUnacknowledged
                        | State::ActiveSilenced
                        | State::RectifiedUnacknowledged
                );
                if needs_ack && ui.small_button("Ack").clicked() {
                    self.alerts.acknowledge(&id);
                }
            });
        }
        if let Some(a) = &self.ahead
            && !a.is_empty()
        {
            ui.separator();
            ui.label(format!(
                "Ahead ({:.0} min, {:.2} NM wide):",
                self.settings.look_ahead_min,
                2.0 * self.settings.look_ahead_half_width / METRES_PER_NM
            ));
            for f in a.iter().take(6) {
                ui.small(format!("{:.2} NM: {}", f.along / METRES_PER_NM, f.what));
            }
        }
    }

    /// Draws the own ship, its track and the AIS targets over the chart.
    pub fn after_chart(&self, ui: &egui::Ui, chart: &ChartView) {
        let Some((rect, view)) = chart.frame() else {
            return;
        };
        let ppp = ui.ctx().pixels_per_point();
        let s = Screen { rect, view, ppp };
        let painter = ui.painter_at(rect);
        let mm = s.points_per_mm();
        let now = self.now();
        // Past track.
        if self.track.len() > 1 {
            let pts: Vec<egui::Pos2> = self.track.iter().map(|p| s.to_pos(*p)).collect();
            painter.add(egui::Shape::line(
                pts,
                egui::Stroke::new(1.5, egui::Color32::from_rgb(0x50, 0x50, 0x50)),
            ));
        }
        // AIS targets: a triangle along the course, with a 6 minute vector.
        for t in self.sensors.targets.values() {
            let r = &t.report;
            let (Some(lat), Some(lon)) = (r.lat, r.lon) else {
                continue;
            };
            let p = LonLat { lat, lon };
            let c = s.to_pos(p);
            if !rect.expand(50.0).contains(c) {
                continue;
            }
            let course = r.heading.map(f64::from).or(r.cog).unwrap_or(0.0);
            #[allow(clippy::cast_possible_truncation)]
            let a = course.to_radians() as f32;
            let rot = |x: f32, y: f32| {
                // x right, y up in mm; turned clockwise by the course.
                let (sin, cos) = a.sin_cos();
                c + egui::vec2((x * cos + y * sin) * mm, -(-x * sin + y * cos) * mm)
            };
            let tri = vec![rot(0.0, 3.0), rot(1.6, -2.0), rot(-1.6, -2.0)];
            painter.add(egui::Shape::closed_line(tri, egui::Stroke::new(1.5, AIS)));
            if let (Some(sog), Some(cog)) = (r.sog_kn, r.cog)
                && sog > 0.2
            {
                let end = dead_reckon(p, cog, sog, VECTOR_MIN * 60.0);
                painter.add(egui::Shape::dashed_line(
                    &[c, s.to_pos(end)],
                    egui::Stroke::new(1.2, AIS),
                    5.0,
                    3.0,
                ));
            }
            painter.text(
                rot(2.5, 0.0),
                egui::Align2::LEFT_CENTER,
                format!("{}", r.mmsi),
                egui::FontId::proportional(11.0),
                AIS,
            );
        }
        // Own ship: S-52 OWNSHP style, two circles, a heading line and a
        // course and speed vector with a tick each minute.
        let Some(p) = self
            .sensors
            .position
            .filter(|p| now - p.at < 60.0)
            .map(|p| p.value)
        else {
            return;
        };
        let lost = self.sensors.current_position(now).is_none();
        let colour = if lost { WARNING } else { SHIP };
        let c = s.to_pos(p);
        if let Some(h) = self.sensors.heading {
            // Heading line to the edge of the chart.
            let far = geodesy::rhumb_direct(p, h.value, view.metres_per_px() * 3000.0);
            painter.line_segment([c, s.to_pos(far)], egui::Stroke::new(1.0, colour));
        }
        if let (Some(cog), Some(sog)) = (self.sensors.cog, self.sensors.sog)
            && sog.value > 0.2
        {
            let end = dead_reckon(p, cog.value, sog.value, VECTOR_MIN * 60.0);
            painter.line_segment([c, s.to_pos(end)], egui::Stroke::new(2.0, VECTOR));
            for m in 1..=6 {
                let q = s.to_pos(dead_reckon(p, cog.value, sog.value, f64::from(m) * 60.0));
                let dir = (s.to_pos(end) - c).normalized();
                let n = egui::vec2(-dir.y, dir.x) * 1.2 * mm;
                painter.line_segment([q - n, q + n], egui::Stroke::new(1.5, VECTOR));
            }
        }
        painter.circle_stroke(c, 3.0 * mm, egui::Stroke::new(1.5, colour));
        painter.circle_stroke(c, 1.5 * mm, egui::Stroke::new(1.5, colour));
        if lost {
            painter.text(
                c + egui::vec2(4.0 * mm, -4.0 * mm),
                egui::Align2::LEFT_BOTTOM,
                "last position",
                egui::FontId::proportional(12.0),
                WARNING,
            );
        }
    }
}

/// Hours, minutes and seconds.
fn hms(s: f64) -> String {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let s = s.max(0.0).round() as u64;
    if s >= 3600 {
        format!("{}h{:02}m", s / 3600, s / 60 % 60)
    } else {
        format!("{}m{:02}s", s / 60, s % 60)
    }
}

/// Maps positions to screen points for one frame.
#[derive(Clone, Copy)]
struct Screen {
    rect: egui::Rect,
    view: View,
    ppp: f32,
}

impl Screen {
    #[allow(clippy::cast_possible_truncation)]
    fn to_pos(self, p: LonLat) -> egui::Pos2 {
        let (x, y) = self.view.to_px(p);
        self.rect.min + egui::vec2(x as f32 / self.ppp, y as f32 / self.ppp)
    }

    #[allow(clippy::cast_possible_truncation)]
    fn points_per_mm(self) -> f32 {
        self.view.px_per_mm as f32 / self.ppp
    }
}
