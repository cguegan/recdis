//! The chart view: a wgpu paint callback inside egui, fed by a background
//! worker that loads cells and builds the scene.

use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use eframe::egui;
use eframe::egui_wgpu::{self, CallbackResources, CallbackTrait, ScreenDescriptor};
use eframe::wgpu;
use recdis_chart::ChartStore;
use recdis_model::geometry::BBox;
use recdis_portrayal::s52::library::Library;
use recdis_portrayal::s52::portray::portray;
use recdis_portrayal::s52::settings::{BoundaryStyle, DisplayCategory, MarinerSettings};
use recdis_portrayal::{ColourToken, Palette};
use recdis_render::view::DEFAULT_PX_PER_MM;
use recdis_render::{ChartRenderer, Scene, View};

use crate::format;

/// Samples per pixel (MSAA) for the whole window.
pub const SAMPLES: u16 = 4;

/// What a scene was built from. A new scene is built when this changes.
#[derive(Debug, Clone, PartialEq)]
struct SceneKey {
    cells: Vec<String>,
    settings: MarinerSettings,
    palette: Palette,
}

struct Built {
    key: SceneKey,
    scene: Result<Scene, String>,
}

/// The chart view and its state.
pub struct ChartView {
    store: Option<Arc<ChartStore>>,
    view: Option<View>,
    /// Box to fit once the view's size is known.
    fit: Option<BBox>,
    settings: MarinerSettings,
    palette: Palette,
    library: Arc<Library>,
    /// Key of the scene on screen and of the one being built.
    shown: Option<SceneKey>,
    building: Option<SceneKey>,
    upload: Option<Arc<Scene>>,
    tx: Sender<Built>,
    rx: Receiver<Built>,
    cursor: Option<recdis_model::LonLat>,
    finer_available: bool,
    message: String,
}

impl ChartView {
    /// Creates the view and its GPU resources. `None` without wgpu.
    pub fn new(cc: &eframe::CreationContext<'_>) -> Option<Self> {
        let rs = cc.wgpu_render_state.as_ref()?;
        let renderer = ChartRenderer::new(&rs.device, rs.target_format, u32::from(SAMPLES));
        rs.renderer.write().callback_resources.insert(renderer);
        let (tx, rx) = mpsc::channel();
        Some(Self {
            store: None,
            view: None,
            fit: None,
            // A yacht's safety contour and depth, not the S-52 default of 30 m.
            settings: MarinerSettings {
                safety_contour: 10.0,
                safety_depth: 10.0,
                boundaries: BoundaryStyle::Symbolized,
                ..MarinerSettings::default()
            },
            library: Arc::new(Library::builtin()),
            palette: Palette::Day,
            shown: None,
            building: None,
            upload: None,
            tx,
            rx,
            cursor: None,
            finer_available: false,
            message: "Open a folder of ENCs.".into(),
        })
    }

    /// Opens a folder of ENCs and shows all of it.
    pub fn open(&mut self, folder: &Path) {
        match ChartStore::open(folder) {
            Ok((store, issues)) => {
                let all = store
                    .cells()
                    .iter()
                    .flat_map(|c| c.bbox.split_antimeridian())
                    .reduce(BBox::union);
                self.message = format!(
                    "{} cells{}",
                    store.cells().len(),
                    if issues.is_empty() {
                        String::new()
                    } else {
                        format!(", {} left out (cancelled or unreadable)", issues.len())
                    }
                );
                self.view = all.map(|b| View::fit(b, 1000, 800, DEFAULT_PX_PER_MM));
                self.fit = all;
                self.store = Some(Arc::new(store));
                self.shown = None;
                self.building = None;
            }
            Err(e) => self.message = e.to_string(),
        }
    }

    /// Palette and safety contour controls.
    pub fn settings_ui(&mut self, ui: &mut egui::Ui) {
        egui::ComboBox::from_id_salt("palette")
            .selected_text(format!("{:?}", self.palette))
            .show_ui(ui, |ui| {
                for p in [Palette::Day, Palette::Dusk, Palette::Night] {
                    ui.selectable_value(&mut self.palette, p, format!("{p:?}"));
                }
            });
        ui.label("Safety contour");
        ui.add(
            egui::DragValue::new(&mut self.settings.safety_contour)
                .range(0.0..=100.0)
                .speed(0.5)
                .suffix(" m"),
        );
        let s = &mut self.settings;
        s.deep_contour = s.deep_contour.max(s.safety_contour);
        s.shallow_contour = s.shallow_contour.min(s.safety_contour);
        s.safety_depth = s.safety_contour;
        egui::ComboBox::from_id_salt("category")
            .selected_text(format!("{:?}", s.category))
            .show_ui(ui, |ui| {
                for c in [
                    DisplayCategory::Base,
                    DisplayCategory::Standard,
                    DisplayCategory::Other,
                ] {
                    ui.selectable_value(&mut s.category, c, format!("{c:?}"));
                }
            });
        ui.checkbox(&mut s.two_shades, "Two shades");
        let mut symbolized = s.boundaries == BoundaryStyle::Symbolized;
        if ui
            .checkbox(&mut symbolized, "Symbolised boundaries")
            .changed()
        {
            s.boundaries = if symbolized {
                BoundaryStyle::Symbolized
            } else {
                BoundaryStyle::Plain
            };
        }
    }

    /// Cursor position, scale and chart messages.
    pub fn status_ui(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if let Some(p) = self.cursor {
                ui.monospace(format!("{}  {}", format::lat(p.lat), format::lon(p.lon)));
                ui.separator();
            }
            if let Some(v) = &self.view {
                ui.monospace(format::scale(v.scale));
                ui.separator();
            }
            if self.building.is_some() {
                ui.spinner();
            }
            if self.finer_available {
                ui.label("Larger scale data available");
                ui.separator();
            }
            ui.label(&self.message);
        });
    }

    fn handle_input(&mut self, ui: &egui::Ui, rect: egui::Rect, response: &egui::Response) {
        let ppp = f64::from(ui.ctx().pixels_per_point());
        let Some(view) = &mut self.view else { return };
        view.width_px = (f64::from(rect.width()) * ppp).round().max(1.0) as u32;
        view.height_px = (f64::from(rect.height()) * ppp).round().max(1.0) as u32;
        // Physical pitch is not known yet; assume 96 dpi per egui point.
        view.px_per_mm = DEFAULT_PX_PER_MM * ppp;
        if let Some(b) = self.fit.take() {
            *view = View::fit(b, view.width_px, view.height_px, view.px_per_mm);
        }
        if response.dragged() {
            let d = response.drag_delta();
            view.pan_px(f64::from(d.x) * ppp, f64::from(d.y) * ppp);
        }
        let local = |p: egui::Pos2| {
            (
                f64::from(p.x - rect.min.x) * ppp,
                f64::from(p.y - rect.min.y) * ppp,
            )
        };
        if let Some(pos) = response.hover_pos() {
            let (x, y) = local(pos);
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            let factor = f64::from(pinch) * (f64::from(scroll) * 0.003).exp();
            if (factor - 1.0).abs() > 1e-6 {
                view.zoom_at(factor, x, y);
            }
            self.cursor = Some(view.to_lonlat(x, y));
        } else {
            self.cursor = None;
        }
        let (w, h) = (f64::from(view.width_px), f64::from(view.height_px));
        ui.input(|i| {
            if i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals) {
                view.zoom_at(2.0, w / 2.0, h / 2.0);
            }
            if i.key_pressed(egui::Key::Minus) {
                view.zoom_at(0.5, w / 2.0, h / 2.0);
            }
        });
    }

    /// Starts building a scene when the cells or settings changed and no
    /// build is running; takes finished builds.
    fn update_scene(&mut self, ctx: &egui::Context) {
        while let Ok(b) = self.rx.try_recv() {
            if self.building.as_ref() == Some(&b.key) {
                self.building = None;
            }
            match b.scene {
                Ok(s) => {
                    self.upload = Some(Arc::new(s));
                    self.shown = Some(b.key);
                }
                Err(e) => self.message = e,
            }
        }
        let (Some(store), Some(view)) = (&self.store, &self.view) else {
            return;
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let sel = store.select(view.bbox(), view.scale as u32);
        self.finer_available = sel.finer_available;
        let key = SceneKey {
            cells: sel.cells.iter().map(|c| c.name.clone()).collect(),
            settings: self.settings,
            palette: self.palette,
        };
        if self.shown.as_ref() == Some(&key) || self.building.is_some() {
            return;
        }
        self.building = Some(key.clone());
        let store = Arc::clone(store);
        let library = Arc::clone(&self.library);
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let scene = key
                .cells
                .iter()
                .map(|n| store.load(n).map_err(|e| e.to_string()))
                .collect::<Result<Vec<_>, _>>()
                .map(|cells| {
                    let refs: Vec<_> = cells.iter().map(AsRef::as_ref).collect();
                    Scene::build(&portray(&refs, &library, &key.settings), key.palette)
                });
            let _ = tx.send(Built { key, scene });
            ctx.request_repaint();
        });
    }

    /// Draws the chart into the remaining space.
    pub fn show(&mut self, ui: &mut egui::Ui) {
        let rect = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(rect, egui::Sense::click_and_drag());
        self.handle_input(ui, rect, &response);
        self.update_scene(ui.ctx());
        let [r, g, b, _] = self.palette.colour(ColourToken::NoData).0;
        ui.painter()
            .rect_filled(rect, 0.0, egui::Color32::from_rgb(r, g, b));
        if let Some(view) = self.view {
            ui.painter().add(egui_wgpu::Callback::new_paint_callback(
                rect,
                ChartCallback {
                    view,
                    upload: self.upload.take(),
                },
            ));
        }
    }
}

struct ChartCallback {
    view: View,
    upload: Option<Arc<Scene>>,
}

impl CallbackTrait for ChartCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Some(r) = resources.get_mut::<ChartRenderer>() {
            if let Some(scene) = &self.upload {
                r.upload(device, scene);
            }
            r.prepare(queue, &self.view);
        }
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &CallbackResources,
    ) {
        if let Some(r) = resources.get::<ChartRenderer>() {
            r.paint(pass);
        }
    }
}
