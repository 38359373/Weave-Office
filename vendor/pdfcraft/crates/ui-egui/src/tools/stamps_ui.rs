//! Custom stamps (Add a stamp ▸ Custom stamps ▸ Create): a PDF page or an image saved in the
//! user's stamp library under a category and a name, then placed like any stamp.

mod design;
pub(crate) mod preview;

use std::sync::Arc;

use egui::{Align, Layout};
use serde::{Deserialize, Serialize};

use crate::theme::{self, Tokens};
use crate::{Dialog, PdfCraftApp, QuickTool, widgets};

/// Stamp files larger than this aren't kept in the library (it lives in the app's settings).
pub const MAX_STAMP_BYTES: usize = 4 << 20;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) const IMPORT_EXTENSIONS: &[&str] = &["pdf", "png", "jpg", "jpeg", "tif", "tiff", "gif", "bmp", "jp2", "j2k", "jpx"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CustomStamp {
    pub category: String,
    pub name: String,
    #[serde(default)]
    pub width_mm: u16,
    /// Keep editable fields alongside the appearance. Older, image-only entries
    /// can still be renamed, resized, or moved between categories.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub design: Option<design::Design>,
    /// The source file's name (its extension tells images from PDFs).
    pub file: String,
    /// The page of a PDF (0-based).
    #[serde(default)]
    pub page: usize,
    #[serde(with = "b64")]
    pub data: Arc<Vec<u8>>,
}

/// A saved PDF mark uses a fresh, single-page file. In particular, never
/// persist the entire input contract when a user picks just one page.
pub fn library_mark_source(file: &str, bytes: &Arc<Vec<u8>>, page: usize) -> Result<Arc<Vec<u8>>, String> {
    if !bytes.starts_with(b"%PDF") && !file.to_ascii_lowercase().ends_with(".pdf") {
        return Ok(bytes.clone());
    }
    pdfcraft_engine::guard(|| {
        let mut session = pdfcraft_engine::Session::new();
        let id = session.open("mark.pdf", None, bytes.clone(), None).map_err(|e| e.to_string())?;
        session.extract(id, &[page]).map_err(|e| e.to_string())
    })
    .map_err(|e| e.to_string())?
}

mod b64 {
    use std::sync::Arc;

    use base64::Engine as _;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &Arc<Vec<u8>>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&base64::engine::general_purpose::STANDARD.encode(v.as_slice()))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Arc<Vec<u8>>, D::Error> {
        let s = String::deserialize(d)?;
        base64::engine::general_purpose::STANDARD.decode(s).map(Arc::new).map_err(serde::de::Error::custom)
    }
}

/// The dialog keeps page selection separate from the source PDF.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StampDraft {
    pub file: String,
    pub data: Arc<Vec<u8>>,
    pub category: String,
    pub name: String,
    pub page: usize,
    pub width_mm: u16,
    design: Option<design::Design>,
    rendered: Option<design::Design>,
    error: Option<String>,
    original: Option<Arc<Vec<u8>>>,
    editing: Option<(usize, CustomStamp)>,
    remove_white: bool,
    keep: bool,
}

impl StampDraft {
    fn new_design() -> Self {
        Self { file: "stamp.png".into(), category: tl!("My stamps").into(), design: Some(Default::default()), keep: true, ..Default::default() }
    }
    fn edit(index: usize, stamp: &CustomStamp) -> Self {
        let original =
            (stamp.design.is_none() && (stamp.data.starts_with(b"\x89PNG") || stamp.data.starts_with(&[255, 216]))).then(|| stamp.data.clone());
        Self {
            file: stamp.file.clone(),
            data: stamp.data.clone(),
            category: stamp.category.clone(),
            name: stamp.name.clone(),
            page: stamp.page.saturating_add(1),
            width_mm: stamp.width_mm,
            design: stamp.design.clone(),
            editing: Some((index, stamp.clone())),
            original,
            keep: true,
            ..Default::default()
        }
    }
    fn label(&self) -> String {
        if self.name.trim().is_empty()
            && let Some(design) = &self.design
        {
            return design.lines.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
        }
        self.name.trim().to_owned()
    }
    fn design_controls(&mut self, ui: &mut egui::Ui, today: (i64, u32, u32)) {
        let Some(d) = &mut self.design else { return };
        ui.horizontal(|ui| {
            widgets::radio_value(ui, &mut d.round, false, tl!("Rectangular stamp"));
            widgets::radio_value(ui, &mut d.round, true, tl!("Round stamp"));
        });
        for (i, label) in [tl!("Name or team"), tl!("Review decision"), tl!("Date or note")].iter().enumerate() {
            ui.horizontal(|ui| {
                ui.add(crate::widgets::line(&mut d.lines[i]).char_limit(40).desired_width(if i == 2 { 150. } else { 226. }).hint_text(*label));
                if i == 2 && ui.button(tl!("Today")).clicked() {
                    d.lines[2] = format!("{:04}-{:02}-{:02}", today.0, today.1, today.2);
                }
            });
        }
        ui.horizontal(|ui| {
            ui.label(if d.round { tl!("Diameter") } else { tl!("Width") });
            ui.add(egui::DragValue::new(&mut d.width).range(12..=100).suffix(" mm"));
            if !d.round {
                ui.label(tl!("Height"));
                ui.add(egui::DragValue::new(&mut d.height).range(10..=70).suffix(" mm"));
            }
        });
        ui.horizontal(|ui| {
            ui.label(tl!("Font size"));
            ui.add(egui::DragValue::new(&mut d.font_size).range(8..=56).suffix(" pt"));
            ui.label(tl!("Color"));
            ui.color_edit_button_srgb(&mut d.ink);
        });
        self.width_mm = d.width;
        if self.rendered.as_ref() != Some(d) {
            self.rendered = Some(d.clone());
            self.error = match d.render() {
                Ok(data) => {
                    self.data = data;
                    None
                }
                Err(e) => {
                    self.data = Default::default();
                    Some(e)
                }
            };
        }
    }

    fn import_controls(&mut self, ui: &mut egui::Ui) {
        ui.add(egui::Label::new(&self.file).truncate());
        if self.data.starts_with(b"%PDF") {
            ui.horizontal(|ui| {
                ui.label(tl!("Page number"));
                ui.add(egui::DragValue::new(&mut self.page).range(1..=9999));
            });
        } else if self.original.is_some()
            && ui.add(widgets::checkbox(&mut self.remove_white, tl!("Remove white background"))).changed()
            && let Some(source) = self.original.as_ref()
        {
            self.error = None;
            if self.remove_white {
                match pdfcraft_engine::SignatureImage::from_bytes(source).and_then(|image| image.remove_white_background(242, 42)) {
                    Ok(image) => self.data = image.bytes().clone(),
                    Err(e) => self.error = Some(e.to_string()),
                }
            } else {
                self.data = source.clone();
            }
        }
        ui.horizontal(|ui| {
            ui.label(tl!("Width"));
            let mut auto = self.width_mm == 0;
            if ui.add(widgets::checkbox(&mut auto, tl!("Auto"))).changed() {
                self.width_mm = if auto { 0 } else { 38 };
            }
            if !auto {
                ui.add(egui::DragValue::new(&mut self.width_mm).range(8..=150).suffix(" mm"));
            }
        });
    }
}

pub(crate) fn create_body(ui: &mut egui::Ui, app: &mut PdfCraftApp, t: &Tokens) -> (bool, bool) {
    let today = app.session.today();
    let d = &mut app.stamp_draft;
    let available = (ui.ctx().content_rect().width() - 72.).clamp(280., 556.);
    ui.set_width(available);
    ui.label(egui::RichText::new(if d.editing.is_some() { tl!("Edit stamp") } else { tl!("Create Custom Stamp") }).font(theme::semibold(18.0)));
    ui.add_space(10.0);
    let mut valid = false;
    let narrow = available < 510.;
    let max_height = (ui.ctx().content_rect().height() - 185.).max(130.);
    egui::ScrollArea::vertical().id_salt("stamp-creation").max_height(max_height).auto_shrink([false, true]).show(ui, |ui| {
        let mut contents = |ui: &mut egui::Ui| {
            ui.vertical(|ui| {
                ui.set_width(254.);
                if d.design.is_some() {
                    d.design_controls(ui, today);
                } else {
                    d.import_controls(ui);
                }
                ui.add_space(6.);
                ui.add(widgets::checkbox(&mut d.keep, tl!("Save to my stamps")));
                if d.keep {
                    ui.horizontal(|ui| {
                        let label = ui.label(tl!("Name:"));
                        let mut hint = d.label();
                        if hint.is_empty() {
                            hint = tl!("Stamp").into();
                        }
                        ui.add(crate::widgets::line(&mut d.name).desired_width(166.).char_limit(56).hint_text(hint)).labelled_by(label.id);
                    });
                    ui.horizontal(|ui| {
                        let label = ui.label(tl!("Category:"));
                        ui.add(crate::widgets::line(&mut d.category).desired_width(142.).char_limit(40)).labelled_by(label.id);
                    });
                }
            });
            ui.vertical(|ui| {
                let w = if narrow { 244. } else { (available - 302.).max(175.) };
                ui.set_width(w);
                let (bounds, _) = ui.allocate_exact_size(egui::vec2(w, if narrow { 110. } else { 212. }), egui::Sense::hover());
                ui.painter().rect_filled(bounds, 5., egui::Color32::WHITE);
                ui.painter().rect_stroke(bounds, 5., egui::Stroke::new(1., t.border), egui::StrokeKind::Inside);
                let preview = if let Some(e) = &d.error {
                    Err(e.clone())
                } else {
                    app.stamp_previews.get(ui.ctx(), &d.file, &d.data, d.page.saturating_sub(1))
                };
                match preview {
                    Ok(p) => {
                        p.draw(ui, bounds.shrink(16.));
                        valid = true;
                    }
                    Err(e) => {
                        ui.colored_label(ui.visuals().error_fg_color, e);
                    }
                }
            });
        };
        if narrow {
            ui.vertical(&mut contents);
        } else {
            ui.horizontal_top(&mut contents);
        }
    });
    let ready = valid && (!d.keep || !d.category.trim().is_empty()) && !d.label().is_empty() && d.data.len() <= MAX_STAMP_BYTES;
    ui.add_space(12.);
    let (mut save, mut cancel) = (false, false);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if ui
            .add_enabled_ui(ready, |ui| {
                widgets::pill_button(ui, if d.editing.is_some() && d.keep { tl!("Update and place") } else { tl!("Place stamp") }, true)
            })
            .inner
            .clicked()
        {
            save = true;
        }
        if widgets::pill_button(ui, tl!("Cancel"), false).clicked() {
            cancel = true;
        }
    });
    (save, cancel)
}

/// The same personal gallery is available from the full palette and the
/// anchored menu. Return true when the user has left to place or create a mark.
pub(crate) fn palette_section(app: &mut PdfCraftApp, ui: &mut egui::Ui, t: &Tokens) -> bool {
    let mut remove = None;
    let mut picked = None;
    let mut edit = None;
    let mut categories: Vec<&str> = app.custom_stamps.iter().map(|s| s.category.as_str()).collect();
    categories.sort_unstable();
    categories.dedup();
    for c in categories {
        // Category names are user input. Do not translate them or change the case.
        ui.add_space(8.);
        ui.label(egui::RichText::new(c).font(theme::semibold(12.)).color(t.text_muted));
        for (i, s) in app.custom_stamps.iter().enumerate().rev().filter(|(_, s)| s.category == c) {
            let active = app.quick_tool == QuickTool::CustomStamp(i);
            ui.push_id(("stamp", i), |ui| {
                ui.horizontal(|ui| {
                    let (r, resp) = ui.allocate_exact_size(egui::vec2((ui.available_width() - 64.).max(146.), 72.), egui::Sense::click());
                    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, s.name.clone()));
                    ui.painter().rect_filled(r, 5., if active || resp.hovered() { t.pressed } else { t.panel });
                    let thumb = egui::Rect::from_min_size(r.min + egui::vec2(4., 4.), egui::vec2(92., 64.));
                    ui.painter().rect_filled(thumb, 4., egui::Color32::WHITE);
                    if ui.is_rect_visible(r)
                        && let Ok(p) = app.stamp_previews.get(ui.ctx(), &s.file, &s.data, s.page)
                    {
                        p.draw(ui, thumb.shrink(5.));
                    }
                    let name = crate::widgets::fit_line(&s.name, (r.width() - 110.).max(36.), |text| {
                        crate::widgets::text_width(ui, text, &theme::semibold(12.))
                    });
                    ui.painter_at(r).text(r.left_center() + egui::vec2(102., 0.), egui::Align2::LEFT_CENTER, name, theme::semibold(12.), t.text);
                    if resp.on_hover_text(&s.name).clicked() {
                        picked = Some(i);
                    }
                    if crate::icons::button(ui, "pencil", 24., false, tl!("Edit stamp")).clicked() {
                        edit = Some(i);
                    }
                    if crate::icons::button(ui, "x", 24., false, tl!("Delete stamp")).clicked() {
                        app.stamp_remove = Some(i);
                    }
                });
                if app.stamp_remove == Some(i) {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(tl!("Remove this saved stamp?"));
                        if ui.button(tl!("Remove")).clicked() {
                            remove = Some(i);
                        }
                        if ui.button(tl!("Cancel")).clicked() {
                            app.stamp_remove = None;
                        }
                    });
                }
            });
        }
    }
    if let Some(i) = remove {
        app.stamp_remove = None;
        app.custom_stamps.remove(i);
        app.stamp_previews.clear();
        app.quick_tool = QuickTool::Select;
    } else if let Some(i) = edit
        && let Some(stamp) = app.custom_stamps.get(i)
    {
        app.stamp_remove = None;
        app.quick_tool = QuickTool::Select;
        app.stamp_draft = StampDraft::edit(i, stamp);
        app.dialog = Some(Dialog::CreateStamp);
        return true;
    } else if let Some(i) = picked {
        app.quick_tool = QuickTool::CustomStamp(i);
        app.notify_tr("Click on the page to place the stamp. Esc cancels.");
        return true;
    }
    if widgets::ghost_button(ui, "plus", tl!("Design a stamp…")).clicked() {
        app.quick_tool = QuickTool::Select;
        app.stamp_draft = StampDraft::new_design();
        app.dialog = Some(Dialog::CreateStamp);
        return true;
    }
    if widgets::ghost_button(ui, "image", tl!("Import a stamp…")).on_hover_text(tl!("From a PDF page or an image")).clicked() {
        app.quick_tool = QuickTool::Select;
        app.pick_stamp_file();
        return true;
    }
    false
}

impl PdfCraftApp {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn read_stamp_path(&mut self, path: std::path::PathBuf) {
        let read_limited = |path: &std::path::Path| -> std::io::Result<Vec<u8>> {
            use std::io::Read;
            let mut bytes = Vec::new();
            std::fs::File::open(path)?.take((MAX_STAMP_BYTES + 1) as u64).read_to_end(&mut bytes)?;
            Ok(bytes)
        };
        match read_limited(&path) {
            Ok(bytes) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.start_custom_stamp(name, bytes);
            }
            Err(e) => self.notify_fmt("Couldn't read {name}: {e}", &[("name", &path.display().to_string()), ("e", &e.to_string())]),
        };
    }

    /// Create ▸ choose a PDF or an image for a new custom stamp.
    pub(crate) fn pick_stamp_file(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            match self.save_override.clone() {
                Some(p) if [".png", ".jpg", ".pdf"].iter().any(|e| p.ends_with(e)) => self.read_stamp_path(p.into()),
                Some(_) => {}
                None => {
                    let dialog = crate::file_dialog::FileDialog::new()
                        .add_filter(tl!("PDF or image"), IMPORT_EXTENSIONS)
                        .set_title(tl!("Select a file for the stamp"));
                    self.ask_one(crate::pickers::Ask::File(dialog), None, Self::read_stamp_path);
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        self.notify_tr("Custom stamps arrive on the web with file pickers for images");
    }

    /// Open the Create Custom Stamp dialog for a file.
    pub fn start_custom_stamp(&mut self, file: String, bytes: Vec<u8>) {
        if bytes.len() > MAX_STAMP_BYTES {
            self.notify_fmt("{file} is too large for a stamp (at most {n} MB)", &[("file", &file), ("n", &(MAX_STAMP_BYTES >> 20).to_string())]);
            return;
        }
        let file = file.rsplit(['/', '\\']).next().unwrap_or_default().to_owned();
        let name = file.rsplit_once('.').map_or(file.as_str(), |(s, _)| s).to_string();
        let category = self.custom_stamps.last().map(|s| s.category.clone()).unwrap_or_else(|| tl!("My stamps").into());
        let data = Arc::new(bytes);
        let original = (data.starts_with(b"\x89PNG") || data.starts_with(&[255, 216])).then(|| data.clone());
        self.stamp_draft = StampDraft { file, data, category, name, page: 1, original, keep: true, ..Default::default() };
        self.dialog = Some(Dialog::CreateStamp);
    }

    /// Save the dialog's stamp in the library and choose it.
    pub(crate) fn save_custom_stamp(&mut self) {
        let d = std::mem::take(&mut self.stamp_draft);
        let name = d.label();
        let file = if d.remove_white { "stamp.png".into() } else { d.file };
        let mut stamp = CustomStamp {
            category: d.category.trim().into(),
            name,
            file,
            width_mm: d.width_mm,
            page: d.page.saturating_sub(1),
            data: d.data,
            design: d.design,
        };
        if d.keep {
            match library_mark_source(&stamp.file, &stamp.data, stamp.page) {
                Ok(data) if data.len() <= MAX_STAMP_BYTES => {
                    stamp.data = data;
                    stamp.page = 0;
                }
                Ok(_) => {
                    self.notify_tr("This page is too large to use as a stamp");
                    return;
                }
                Err(e) => {
                    self.notify(e);
                    return;
                }
            }
            let index = if let Some((i, old)) = d.editing {
                let Some(entry) = self.custom_stamps.get_mut(i).filter(|s| **s == old) else {
                    self.notify_tr("The stamp library changed. Please select the stamp again.");
                    return;
                };
                *entry = stamp;
                i
            } else {
                self.custom_stamps.push(stamp);
                self.custom_stamps.len() - 1
            };
            self.stamp_previews.clear();
            self.quick_tool = QuickTool::CustomStamp(index);
        } else {
            self.one_time_stamp = Some(stamp);
            self.quick_tool = QuickTool::CustomStamp(usize::MAX);
        }
        self.notify_tr("Click on the page to place the stamp. Esc cancels.");
    }
}

/// The custom stamps for `persist` (kept small: base64 of each file).
pub(crate) fn encode(stamps: &[CustomStamp]) -> serde_json::Value {
    serde_json::to_value(stamps).unwrap_or_default()
}

/// Read stamps back; malformed entries are dropped.
pub(crate) fn decode(v: &serde_json::Value) -> Vec<CustomStamp> {
    v.as_array()
        .map(|a| a.iter().filter_map(|x| serde_json::from_value::<CustomStamp>(x.clone()).ok()).filter(|s| s.data.len() <= MAX_STAMP_BYTES).collect())
        .unwrap_or_default()
}
