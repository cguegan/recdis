//! The route editor: plan a route on the chart.
//!
//! In edit mode, a click on the chart adds a waypoint at the end of the
//! route, a waypoint can be dragged to move it, and a right click on a
//! waypoint deletes it. The route panel lists the waypoints and legs
//! (course, distance, rhumb line or great circle, cross-track limits) and
//! saves and opens routes as RTZ (IEC 61174). The route is drawn with its
//! cross-track corridor; the cross-track distance of the pointer is shown
//! in the panel.
//!
//! "Check route" checks every leg's corridor against the charts in a
//! background thread (land, the safety contour, hazards, areas with
//! special conditions) and lists what it finds; the findings are marked
//! on the chart and a click on one goes to it.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};

use eframe::egui;
use recdis_model::LonLat;
use recdis_render::View;
use recdis_route::check::{self, CheckSettings, Finding, Severity};
use recdis_route::geodesy::{self, LegKind};
use recdis_route::{METRES_PER_NM, Route, Waypoint, rtz};

use crate::chart_view::ChartView;
use crate::format;

/// Pointer distance, in points, within which a waypoint is hit.
const HIT: f32 = 10.0;
/// Planned route colour: S-52 PLRTE (orange-red) in the day palette.
const ROUTE: egui::Color32 = egui::Color32::from_rgb(0xf0, 0x60, 0x20);
/// Danger and caution colours of the check findings.
const DANGER: egui::Color32 = egui::Color32::from_rgb(0xe0, 0x20, 0x20);
const CAUTION: egui::Color32 = egui::Color32::from_rgb(0xe0, 0x90, 0x00);

fn severity_colour(s: Severity) -> egui::Color32 {
    match s {
        Severity::Danger => DANGER,
        Severity::Caution => CAUTION,
    }
}

/// The result of a route check.
struct Checked {
    /// The route as it was checked.
    route: Route,
    settings: CheckSettings,
    cells: usize,
    findings: Vec<Finding>,
}

/// Maps between positions and screen points for one frame.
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

    fn to_lonlat(self, p: egui::Pos2) -> LonLat {
        let d = (p - self.rect.min) * self.ppp;
        self.view.to_lonlat(f64::from(d.x), f64::from(d.y))
    }
}

/// The route being planned and the editor's state.
pub struct RouteEditor {
    route: Route,
    /// The panel is shown.
    open: bool,
    /// Clicks on the chart add waypoints.
    editing: bool,
    selected: Option<usize>,
    dragging: Option<usize>,
    file: Option<PathBuf>,
    message: String,
    /// The pointer's position relative to the route, for the panel.
    pointer: Option<LonLat>,
    /// A check running in the background.
    checking: Option<Receiver<Result<Checked, String>>>,
    checked: Option<Checked>,
    /// The finding selected in the list.
    finding: Option<usize>,
    /// A position to centre the chart on.
    go_to: Option<LonLat>,
    /// The mariner asked to monitor the route.
    monitor_request: bool,
}

impl RouteEditor {
    pub fn new() -> Self {
        Self {
            route: Route {
                name: "New route".into(),
                waypoints: Vec::new(),
            },
            open: false,
            editing: false,
            selected: None,
            dragging: None,
            file: None,
            message: String::new(),
            pointer: None,
            checking: None,
            checked: None,
            finding: None,
            go_to: None,
            monitor_request: false,
        }
    }

    /// The route being planned.
    pub fn route(&self) -> &Route {
        &self.route
    }

    /// The route to monitor, once, when the mariner pressed Monitor.
    pub fn take_monitor_request(&mut self) -> Option<Route> {
        std::mem::take(&mut self.monitor_request).then(|| self.route.clone())
    }

    /// The "Route" menu.
    pub fn menu_ui(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("Route", |ui| {
            if ui.button("New route").clicked() {
                *self = Self {
                    open: true,
                    editing: true,
                    ..Self::new()
                };
                ui.close();
            }
            if ui.button("Open RTZ…").clicked() {
                self.open_file();
                ui.close();
            }
            if ui.button("Save RTZ…").clicked() {
                self.save_file();
                ui.close();
            }
            ui.separator();
            if ui.checkbox(&mut self.open, "Show route panel").clicked() {
                ui.close();
            }
        });
    }

    fn open_file(&mut self) {
        let Some(f) = rfd::FileDialog::new()
            .add_filter("RTZ route", &["rtz", "RTZ", "xml"])
            .pick_file()
        else {
            return;
        };
        self.open_path(&f);
    }

    /// Opens an RTZ route file.
    pub fn open_path(&mut self, f: &std::path::Path) {
        let f = f.to_path_buf();
        match std::fs::read_to_string(&f)
            .map_err(|e| e.to_string())
            .and_then(|t| rtz::read(&t).map_err(|e| e.to_string()))
        {
            Ok(r) => {
                self.message = format!("Opened {} ({} waypoints)", f.display(), r.waypoints.len());
                self.route = r;
                self.file = Some(f);
                self.open = true;
                self.editing = false;
                self.selected = None;
            }
            Err(e) => {
                self.message = format!("{}: {e}", f.display());
                self.open = true;
            }
        }
    }

    fn save_file(&mut self) {
        let mut dialog = rfd::FileDialog::new().add_filter("RTZ route", &["rtz"]);
        dialog = match &self.file {
            Some(f) => dialog.set_file_name(
                f.file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
            ),
            None => dialog.set_file_name(format!("{}.rtz", self.route.name)),
        };
        let Some(f) = dialog.save_file() else { return };
        match std::fs::write(&f, rtz::write(&self.route)) {
            Ok(()) => {
                self.message = format!("Saved {}", f.display());
                self.file = Some(f);
            }
            Err(e) => self.message = format!("{}: {e}", f.display()),
        }
    }

    fn screen(ctx: &egui::Context, chart: &ChartView) -> Option<Screen> {
        let (rect, view) = chart.frame()?;
        Some(Screen {
            rect,
            view,
            ppp: ctx.pixels_per_point(),
        })
    }

    fn hit(&self, s: Screen, at: egui::Pos2) -> Option<usize> {
        self.route
            .waypoints
            .iter()
            .enumerate()
            .map(|(i, w)| (i, s.to_pos(w.pos).distance(at)))
            .filter(|(_, d)| *d <= HIT)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// Before the chart takes its input: starts, follows and ends a
    /// waypoint drag, and turns the pick report off while editing.
    pub fn before_chart(&mut self, ctx: &egui::Context, chart: &mut ChartView) {
        chart.pick_enabled = !self.editing;
        if let Some(p) = self.go_to.take() {
            let scale = chart
                .frame()
                .map_or(20_000.0, |(_, v)| v.scale.min(20_000.0));
            chart.go_to(p, scale);
        }
        let Some(s) = Self::screen(ctx, chart) else {
            return;
        };
        let (pressed, down, pos) = ctx.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.interact_pos(),
            )
        });
        if self.editing
            && pressed
            && let Some(p) = pos.filter(|p| s.rect.contains(*p))
            && let Some(i) = self.hit(s, p)
        {
            self.dragging = Some(i);
            self.selected = Some(i);
        }
        if let Some(i) = self.dragging {
            if down {
                if let (Some(p), Some(w)) = (pos, self.route.waypoints.get_mut(i)) {
                    w.pos = s.to_lonlat(p);
                }
            } else {
                self.dragging = None;
            }
        }
        chart.pan_enabled = self.dragging.is_none();
    }

    /// After the chart is drawn: draws the route and takes clicks.
    pub fn after_chart(&mut self, ui: &egui::Ui, chart: &ChartView, response: &egui::Response) {
        let Some(s) = Self::screen(ui.ctx(), chart) else {
            return;
        };
        self.pointer = response.hover_pos().map(|p| s.to_lonlat(p));
        if self.editing
            && self.dragging.is_none()
            && let Some(p) = response.interact_pointer_pos()
        {
            if response.clicked() {
                match self.hit(s, p) {
                    Some(i) => self.selected = Some(i),
                    None => self.add(s.to_lonlat(p)),
                }
            } else if response.secondary_clicked()
                && let Some(i) = self.hit(s, p)
            {
                self.route.waypoints.remove(i);
                self.selected = None;
                self.rename();
            }
        }
        self.draw(ui, s);
    }

    fn add(&mut self, pos: LonLat) {
        let mut w = Waypoint::new(String::new(), pos);
        // A new leg copies the previous leg's settings.
        if let Some(last) = self
            .route
            .waypoints
            .last()
            .filter(|_| self.route.waypoints.len() > 1)
        {
            w.leg = last.leg;
            w.xtd_port = last.xtd_port;
            w.xtd_starboard = last.xtd_starboard;
        }
        self.route.waypoints.push(w);
        self.selected = Some(self.route.waypoints.len() - 1);
        self.rename();
    }

    /// Gives unnamed waypoints their number.
    fn rename(&mut self) {
        for (i, w) in self.route.waypoints.iter_mut().enumerate() {
            if w.name.is_empty() || w.name.starts_with("WP") && w.name[2..].parse::<usize>().is_ok()
            {
                w.name = format!("WP{:02}", i + 1);
            }
        }
    }

    fn draw(&self, ui: &egui::Ui, s: Screen) {
        let painter = ui.painter_at(s.rect);
        let wps = &self.route.waypoints;
        for pair in wps.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            let pts = leg_points(b.leg, a.pos, b.pos);
            // Cross-track corridor: the leg offset to port and starboard.
            let side = |dist: f64, turn: f64| -> Vec<egui::Pos2> {
                pts.windows(2)
                    .map(|w| (w[0], geodesy::inverse(b.leg, w[0], w[1]).initial_course))
                    .chain(std::iter::once((
                        *pts.last().unwrap_or(&b.pos),
                        geodesy::inverse(b.leg, a.pos, b.pos).final_course,
                    )))
                    .map(|(p, c)| s.to_pos(geodesy::geodesic_direct(p, c + turn, dist)))
                    .collect()
            };
            let port = side(a_or(b.xtd_port), -90.0);
            let starboard = side(a_or(b.xtd_starboard), 90.0);
            let fill = egui::Color32::from_rgba_unmultiplied(0xf0, 0x60, 0x20, 28);
            let mut ring = port.clone();
            ring.extend(starboard.iter().rev());
            for quad in port.windows(2).zip(starboard.windows(2)) {
                let poly = vec![quad.0[0], quad.0[1], quad.1[1], quad.1[0]];
                painter.add(egui::Shape::convex_polygon(poly, fill, egui::Stroke::NONE));
            }
            let edge = egui::Stroke::new(
                1.0,
                egui::Color32::from_rgba_unmultiplied(0xf0, 0x60, 0x20, 140),
            );
            painter.add(egui::Shape::dashed_line(&port, edge, 6.0, 4.0));
            painter.add(egui::Shape::dashed_line(&starboard, edge, 6.0, 4.0));
            let line: Vec<egui::Pos2> = pts.iter().map(|p| s.to_pos(*p)).collect();
            painter.add(egui::Shape::line(line, egui::Stroke::new(2.5, ROUTE)));
            // Course and distance at mid-leg.
            let inv = geodesy::inverse(b.leg, a.pos, b.pos);
            let mid = s.to_pos(geodesy::along(b.leg, a.pos, b.pos, inv.distance / 2.0));
            painter.text(
                mid + egui::vec2(6.0, -6.0),
                egui::Align2::LEFT_BOTTOM,
                format!(
                    "{:05.1}°  {:.1} NM",
                    inv.initial_course,
                    inv.distance / METRES_PER_NM
                ),
                egui::FontId::proportional(13.0),
                ROUTE,
            );
        }
        for (i, w) in wps.iter().enumerate() {
            let c = s.to_pos(w.pos);
            let selected = self.selected == Some(i);
            painter.circle_stroke(
                c,
                7.0,
                egui::Stroke::new(if selected { 3.0 } else { 2.0 }, ROUTE),
            );
            painter.text(
                c + egui::vec2(9.0, 9.0),
                egui::Align2::LEFT_TOP,
                &w.name,
                egui::FontId::proportional(13.0),
                ROUTE,
            );
        }
        if let Some(c) = &self.checked {
            for (i, f) in c.findings.iter().enumerate() {
                let p = s.to_pos(f.pos);
                let colour = severity_colour(f.severity);
                let (r, w) = if self.finding == Some(i) {
                    (13.0, 3.5)
                } else {
                    (8.0, 2.0)
                };
                painter.circle(
                    p,
                    r,
                    colour.gamma_multiply(0.25),
                    egui::Stroke::new(w, colour),
                );
                painter.text(
                    p,
                    egui::Align2::CENTER_CENTER,
                    "!",
                    egui::FontId::proportional(13.0),
                    colour,
                );
            }
        }
    }

    /// The route panel.
    pub fn panel_ui(&mut self, ui: &mut egui::Ui, chart: &ChartView) {
        self.poll_check(ui.ctx());
        if !self.open {
            return;
        }
        egui::Panel::right("route")
            .resizable(true)
            .default_size(430.0)
            .show(ui, |ui| self.panel_contents(ui, chart));
    }

    /// Starts checking the route against the charts on screen.
    fn start_check(&mut self, chart: &ChartView) {
        let Some(store) = chart.store() else {
            self.message = "No charts to check the route against.".into();
            return;
        };
        let (safety_contour, safety_depth) = chart.safety();
        let settings = CheckSettings {
            safety_contour,
            safety_depth,
        };
        let route = self.route.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = (|| {
                let bbox = route_bbox(&route).ok_or("The route has no legs.")?;
                let cells = store
                    .cells_in(bbox)
                    .iter()
                    .map(|c| store.load(&c.name).map_err(|e| e.to_string()))
                    .collect::<Result<Vec<_>, _>>()?;
                let refs: Vec<&recdis_model::Dataset> = cells.iter().map(AsRef::as_ref).collect();
                let findings = check::check_route(&route, &refs, &settings);
                Ok(Checked {
                    route,
                    settings,
                    cells: cells.len(),
                    findings,
                })
            })();
            let _ = tx.send(result);
        });
        self.checking = Some(rx);
        self.finding = None;
    }

    fn poll_check(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.checking else { return };
        match rx.try_recv() {
            Ok(Ok(c)) => {
                self.checked = Some(c);
                self.checking = None;
            }
            Ok(Err(e)) => {
                self.message = e;
                self.checking = None;
            }
            Err(mpsc::TryRecvError::Empty) => ctx.request_repaint(),
            Err(mpsc::TryRecvError::Disconnected) => self.checking = None,
        }
    }

    fn check_ui(&mut self, ui: &mut egui::Ui, chart: &ChartView) {
        ui.horizontal(|ui| {
            let can = self.route.waypoints.len() > 1 && self.checking.is_none();
            if ui
                .add_enabled(can, egui::Button::new("Check route"))
                .clicked()
            {
                self.start_check(chart);
            }
            if self.checking.is_some() {
                ui.spinner();
                ui.label("Checking…");
            }
        });
        let Some(c) = &self.checked else { return };
        let dangers = c
            .findings
            .iter()
            .filter(|f| f.severity == Severity::Danger)
            .count();
        let cautions = c.findings.len() - dangers;
        let summary = format!(
            "Safety contour {} m, safety depth {} m, {} cells: {dangers} danger(s), {cautions} caution(s)",
            c.settings.safety_contour, c.settings.safety_depth, c.cells
        );
        if c.findings.is_empty() {
            ui.colored_label(
                egui::Color32::from_rgb(0x20, 0x90, 0x40),
                format!("✔ {summary}"),
            );
        } else {
            ui.colored_label(if dangers > 0 { DANGER } else { CAUTION }, summary);
        }
        let (contour, depth) = chart.safety();
        if c.route != self.route
            || c.settings.safety_contour != contour
            || c.settings.safety_depth != depth
        {
            ui.small("The route or the safety settings changed since the check: check again.");
        }
        let mut clicked = None;
        egui::ScrollArea::vertical()
            .id_salt("findings")
            .max_height(180.0)
            .show(ui, |ui| {
                for (i, f) in c.findings.iter().enumerate() {
                    let at = if f.to - f.along < 1.0 {
                        format!("at {:.2} NM", f.along / METRES_PER_NM)
                    } else {
                        format!(
                            "{:.2}–{:.2} NM",
                            f.along / METRES_PER_NM,
                            f.to / METRES_PER_NM
                        )
                    };
                    let text = egui::RichText::new(format!(
                        "Leg {} {at}: {}  ({})",
                        f.leg + 1,
                        f.what,
                        f.cell
                    ))
                    .color(severity_colour(f.severity));
                    if ui.selectable_label(self.finding == Some(i), text).clicked() {
                        clicked = Some((i, f.pos));
                    }
                }
            });
        if let Some((i, p)) = clicked {
            self.finding = Some(i);
            self.go_to = Some(p);
        }
    }

    fn panel_contents(&mut self, ui: &mut egui::Ui, chart: &ChartView) {
        ui.horizontal(|ui| {
            ui.heading("Route");
            ui.text_edit_singleline(&mut self.route.name);
        });
        ui.horizontal(|ui| {
            ui.toggle_value(&mut self.editing, "✏ Edit on chart");
            if ui.button("Reverse").clicked() {
                reverse(&mut self.route);
            }
            if ui
                .add_enabled(
                    self.route.waypoints.len() > 1,
                    egui::Button::new("▶ Monitor"),
                )
                .on_hover_text("Follow this route with the own ship")
                .clicked()
            {
                self.monitor_request = true;
                self.editing = false;
            }
            if ui
                .add_enabled(
                    self.selected.is_some(),
                    egui::Button::new("Delete waypoint"),
                )
                .clicked()
                && let Some(i) = self.selected.take()
                && i < self.route.waypoints.len()
            {
                self.route.waypoints.remove(i);
                self.rename();
            }
        });
        if self.editing {
            ui.small("Click the chart to add a waypoint, drag one to move it, right-click one to delete it.");
        }
        let legs = self.route.legs();
        ui.label(format!(
            "{} waypoints, {} legs, {:.1} NM",
            self.route.waypoints.len(),
            legs.len(),
            self.route.length() / METRES_PER_NM
        ));
        if let Some(p) = self.pointer
            && let Some(x) = self.route.cross_track(p)
        {
            let side = if x.xtd >= 0.0 { "starboard" } else { "port" };
            ui.label(format!(
                "Pointer: {:.2} NM to {side} of leg {}{}",
                x.xtd.abs() / METRES_PER_NM,
                x.leg + 1,
                if x.inside { "" } else { " (outside the limit)" }
            ));
        }
        if !self.message.is_empty() {
            ui.small(&self.message);
        }
        ui.separator();
        self.check_ui(ui, chart);
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("waypoints")
            .show(ui, |ui| {
                egui::Grid::new("waypoints")
                    .striped(true)
                    .num_columns(7)
                    .show(ui, |ui| {
                        for h in [
                            "",
                            "Name",
                            "Position",
                            "Leg",
                            "Course",
                            "Dist NM",
                            "XTD P/S NM",
                        ] {
                            ui.strong(h);
                        }
                        ui.end_row();
                        let n = self.route.waypoints.len();
                        for i in 0..n {
                            let selected = self.selected == Some(i);
                            if ui
                                .selectable_label(selected, format!("{}", i + 1))
                                .clicked()
                            {
                                self.selected = Some(i);
                            }
                            let w = &mut self.route.waypoints[i];
                            ui.add_sized([72.0, 18.0], egui::TextEdit::singleline(&mut w.name));
                            ui.monospace(format!(
                                "{}\n{}",
                                format::lat(w.pos.lat),
                                format::lon(w.pos.lon)
                            ));
                            if i == 0 {
                                ui.label("");
                                ui.label("");
                                ui.label("");
                                ui.label("");
                            } else {
                                egui::ComboBox::from_id_salt(("leg", i))
                                    .width(60.0)
                                    .selected_text(match w.leg {
                                        LegKind::Rhumb => "RL",
                                        LegKind::Geodesic => "GC",
                                    })
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(
                                            &mut w.leg,
                                            LegKind::Rhumb,
                                            "RL rhumb line",
                                        );
                                        ui.selectable_value(
                                            &mut w.leg,
                                            LegKind::Geodesic,
                                            "GC great circle",
                                        );
                                    });
                                let l = &legs[i - 1];
                                ui.monospace(format!("{:05.1}°", l.inverse.initial_course));
                                ui.monospace(format!("{:.2}", l.inverse.distance / METRES_PER_NM));
                                ui.horizontal(|ui| {
                                    nm_value(ui, &mut w.xtd_port);
                                    nm_value(ui, &mut w.xtd_starboard);
                                });
                            }
                            ui.end_row();
                        }
                    });
            });
    }
}

/// The area a route's corridors may reach: the waypoints' box widened by
/// the widest cross-track limit. `None` for fewer than two waypoints.
fn route_bbox(route: &Route) -> Option<recdis_model::geometry::BBox> {
    if route.waypoints.len() < 2 {
        return None;
    }
    let mut b = recdis_model::geometry::BBox::of_points(route.waypoints.iter().map(|w| &w.pos))?;
    let widest = route
        .waypoints
        .iter()
        .map(|w| w.xtd_port.max(w.xtd_starboard))
        .fold(0.0, f64::max);
    // Degrees of latitude, and of longitude at the box's highest latitude;
    // great circle legs may also bow out of the box.
    let dlat = widest / 111_000.0 + 0.01;
    let coslat = b
        .south
        .abs()
        .max(b.north.abs())
        .to_radians()
        .cos()
        .max(0.05);
    let bow = if route.waypoints.iter().any(|w| w.leg == LegKind::Geodesic) {
        (b.east - b.west).max(b.north - b.south) * 0.1
    } else {
        0.0
    };
    b.south = (b.south - dlat - bow).max(-90.0);
    b.north = (b.north + dlat + bow).min(90.0);
    b.west -= dlat / coslat + bow;
    b.east += dlat / coslat + bow;
    Some(b)
}

/// A cross-track limit, never drawn narrower than 1 m.
fn a_or(m: f64) -> f64 {
    m.max(1.0)
}

/// Edits a distance kept in metres, shown in nautical miles.
fn nm_value(ui: &mut egui::Ui, metres: &mut f64) {
    let mut nm = *metres / METRES_PER_NM;
    if ui
        .add(
            egui::DragValue::new(&mut nm)
                .range(0.01..=10.0)
                .speed(0.01)
                .fixed_decimals(2),
        )
        .changed()
    {
        *metres = nm * METRES_PER_NM;
    }
}

/// Points along a leg for drawing: a rhumb line is straight on the
/// Mercator chart, a great circle is not.
fn leg_points(kind: LegKind, a: LonLat, b: LonLat) -> Vec<LonLat> {
    let n = match kind {
        LegKind::Rhumb => 2,
        LegKind::Geodesic => 32,
    };
    geodesy::divide(kind, a, b, n)
}

/// Reverses a route: waypoints in the other order, each leg keeping its
/// settings, with port and starboard limits exchanged.
fn reverse(route: &mut Route) {
    let n = route.waypoints.len();
    if n < 2 {
        return;
    }
    let legs: Vec<(LegKind, f64, f64)> = route
        .waypoints
        .iter()
        .skip(1)
        .map(|w| (w.leg, w.xtd_port, w.xtd_starboard))
        .collect();
    route.waypoints.reverse();
    for (i, (kind, port, starboard)) in legs.into_iter().rev().enumerate() {
        let w = &mut route.waypoints[i + 1];
        w.leg = kind;
        w.xtd_port = starboard;
        w.xtd_starboard = port;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reverses_routes() {
        let p = |lat, lon| LonLat { lon, lat };
        let mut r = Route {
            name: "r".into(),
            waypoints: vec![
                Waypoint::new("A", p(43.0, 7.0)),
                Waypoint {
                    xtd_port: 100.0,
                    xtd_starboard: 200.0,
                    leg: LegKind::Geodesic,
                    ..Waypoint::new("B", p(43.1, 7.1))
                },
                Waypoint::new("C", p(43.2, 7.3)),
            ],
        };
        reverse(&mut r);
        let names: Vec<&str> = r.waypoints.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(names, ["C", "B", "A"]);
        // The leg B to A was A to B.
        assert_eq!(r.waypoints[2].leg, LegKind::Geodesic);
        assert_eq!(r.waypoints[2].xtd_port, 200.0);
        assert_eq!(r.waypoints[2].xtd_starboard, 100.0);
        assert_eq!(r.waypoints[1].leg, LegKind::Rhumb);
    }
}
