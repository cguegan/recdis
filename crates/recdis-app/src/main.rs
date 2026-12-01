//! Recdis desktop application.
//!
//! Phase 1: open a folder of ENCs, pan and zoom the chart, read the cursor
//! position and the display scale. The portrayal is the plain Phase 1
//! portrayal, not S-52: this build is not for navigation.
//!
//! Usage: `recdis [folder]`. The folder is an exchange set (with
//! `CATALOG.031`) or any tree of S-57 cells.

mod chart_view;
mod format;

use std::path::PathBuf;

use eframe::egui;

use chart_view::ChartView;

fn main() -> eframe::Result {
    let folder = std::env::args_os().nth(1).map(PathBuf::from);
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
            Ok(Box::new(App::new(view, folder)))
        }),
    )
}

struct App {
    chart: ChartView,
    folder_text: String,
}

impl App {
    fn new(mut chart: ChartView, folder: Option<PathBuf>) -> Self {
        let folder_text = folder
            .as_ref()
            .map(|f| f.display().to_string())
            .unwrap_or_default();
        if let Some(f) = folder {
            chart.open(&f);
        }
        Self { chart, folder_text }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Panel::top("toolbar").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("ENC folder");
                let field = ui.add(
                    egui::TextEdit::singleline(&mut self.folder_text)
                        .desired_width(380.0)
                        .hint_text("folder with CATALOG.031 or .000 cells"),
                );
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui.button("Open").clicked() || enter {
                    self.chart.open(&PathBuf::from(self.folder_text.trim()));
                }
                ui.separator();
                self.chart.settings_ui(ui);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.colored_label(
                        egui::Color32::from_rgb(0xd0, 0x30, 0x30),
                        "NOT FOR NAVIGATION - development build",
                    );
                });
            });
        });
        egui::Panel::bottom("status").show(ui, |ui| {
            self.chart.status_ui(ui);
        });
        egui::CentralPanel::no_frame().show(ui, |ui| self.chart.show(ui));
    }
}
