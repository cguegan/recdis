//! Recdis desktop application.
//!
//! Phase 1: open a folder of ENCs, pan and zoom the chart, read the cursor
//! position and the display scale. The portrayal is the plain Phase 1
//! portrayal, not S-52: this build is not for navigation.
//!
//! Usage: `recdis [folder] [--centre LAT LON --scale N] [--route FILE.rtz]
//! [--monitor] [--udp PORT | --tcp HOST:PORT] [--follow] [--safety M]`. Without a folder
//! the app shows its chart library (Charts > Import exchange set, S-63
//! settings; see the `charts` module). A folder given is an
//! exchange set (with `CATALOG.031`) or any tree of S-57 cells. Click the
//! chart for the pick report: the features there, in words.

mod chart_view;
mod charts;
mod format;
mod navigation;
mod route_editor;

use std::path::PathBuf;

use eframe::egui;

use chart_view::ChartView;
use charts::{Charts, MenuAction};
use navigation::Navigation;
use route_editor::RouteEditor;

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let folder = args
        .first()
        .filter(|a| !a.starts_with("--"))
        .map(PathBuf::from);
    let arg = |name: &str, n: usize| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + n))
            .and_then(|v| v.parse::<f64>().ok())
    };
    let start = match (arg("--centre", 1), arg("--centre", 2), arg("--scale", 1)) {
        (Some(lat), Some(lon), Some(scale)) => Some((recdis_model::LonLat { lon, lat }, scale)),
        _ => None,
    };
    let route = args
        .iter()
        .position(|a| a == "--route")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from);
    let value = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let udp = value("--udp").and_then(|v| v.parse::<u16>().ok());
    let tcp = value("--tcp");
    let monitor = args.iter().any(|a| a == "--monitor");
    let follow = args.iter().any(|a| a == "--follow");
    let safety = value("--safety").and_then(|v| v.parse::<f64>().ok());
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Recdis")
            .with_inner_size([1400.0, 900.0]),
        multisampling: chart_view::SAMPLES,
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        "Recdis",
        options,
        Box::new(move |cc| {
            let view = ChartView::new(cc).ok_or("Recdis needs the wgpu renderer")?;
            let mut app = App::new(view, folder);
            if let Some(r) = &route {
                app.route.open_path(r);
                if monitor {
                    app.nav.monitor(app.route.route().clone());
                }
            }
            if let Some(p) = udp {
                app.nav.listen_udp(p);
            }
            if let Some(a) = &tcp {
                app.nav.connect_tcp(a);
            }
            app.nav.follow = follow;
            if let Some(s) = safety {
                app.chart.set_safety(s);
            }
            if let Some((centre, scale)) = start {
                app.chart.go_to(centre, scale);
            }
            Ok(Box::new(app))
        }),
    )
}

struct App {
    chart: ChartView,
    charts: Charts,
    route: RouteEditor,
    nav: Navigation,
    /// Whether the chart shows the library (rather than a folder opened
    /// directly), so it reopens when the library changes.
    showing_library: bool,
}

impl App {
    fn new(chart: ChartView, folder: Option<PathBuf>) -> Self {
        let mut app = Self {
            chart,
            charts: Charts::new(),
            route: RouteEditor::new(),
            nav: Navigation::new(),
            showing_library: false,
        };
        if let Some(f) = folder {
            app.chart.open(&f);
        } else if app.charts.has_cells() {
            app.show_library();
        } else {
            // The library is empty: it shows as soon as charts are imported.
            app.showing_library = true;
            app.chart.set_message(
                "The chart library is empty: Charts > Import exchange set, or drop a folder here.",
            );
        }
        app
    }

    fn show_library(&mut self) {
        match self.charts.open_store() {
            Ok((store, left_out)) => {
                self.chart.show_store(store, left_out);
                self.showing_library = true;
            }
            Err(e) => self.chart.set_message(e),
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.charts.take_dropped(&ctx);
        egui::Panel::top("toolbar").show(ui, |ui| {
            ui.horizontal(|ui| {
                match self.charts.menu_ui(ui) {
                    MenuAction::None => {}
                    MenuAction::ShowLibrary => self.show_library(),
                    MenuAction::OpenFolder(f) => {
                        self.chart.open(&f);
                        self.showing_library = false;
                    }
                }
                self.route.menu_ui(ui);
                self.nav.menu_ui(ui);
                ui.separator();
                self.chart.settings_ui(ui);
            });
        });
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                self.nav.status_ui(ui);
                self.chart.status_ui(ui);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.colored_label(
                        egui::Color32::from_rgb(0xd0, 0x30, 0x30),
                        "NOT FOR NAVIGATION - development build",
                    );
                });
            });
        });
        self.nav.poll(&ctx, &self.chart);
        self.nav.panel_ui(ui);
        self.route.panel_ui(ui, &self.chart);
        if let Some(r) = self.route.take_monitor_request() {
            self.nav.monitor(r);
        }
        self.nav.before_chart(&mut self.chart);
        self.route.before_chart(&ctx, &mut self.chart);
        egui::CentralPanel::no_frame().show(ui, |ui| {
            let response = self.chart.show(ui);
            self.route.after_chart(ui, &self.chart, &response);
            self.nav.after_chart(ui, &self.chart);
        });
        self.chart.pick_ui(&ctx);
        self.charts.windows_ui(&ctx);
        if self.charts.take_changed() && self.showing_library {
            self.show_library();
        }
    }
}
