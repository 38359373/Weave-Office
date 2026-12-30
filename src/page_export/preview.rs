//! Render just the visible export thumbnails. The worker has one request in
//! flight, never an unbounded queue when scrolling a long document.
use super::{ColorMode, Mode, Plan, Snapshot};
use crate::language::tr;
use eframe::egui;
use pdfcraft_render::{PageRenderer, RenderRequest};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc;
use std::time::Duration;

// Keep the same pixel budget even for a large set of short, wide pages.
const SIDE: u16 = 800;
type Key = (usize, ColorMode, u16);
fn tile_resolution(visible: usize) -> u16 {
    let count = visible.max(8).next_power_of_two();
    (f32::from(SIDE) * (8. / count as f32).sqrt()).max(16.) as u16
}
type Raster = Result<egui::ColorImage, String>;
struct Worker {
    request: mpsc::Sender<Key>,
    ready: mpsc::Receiver<(Key, Raster)>,
    busy: bool,
}
impl Worker {
    fn new(snapshot: &Snapshot, ctx: &egui::Context) -> Result<Self, String> {
        let source = snapshot.source.clone();
        let wake = ctx.clone();
        let (request, input) = mpsc::channel::<Key>();
        let (tx, ready) = mpsc::channel();
        std::thread::Builder::new()
            .name("page-preview".into())
            .spawn(move || {
                let mut renderer = PageRenderer::new(source.bytes, source.config);
                while let Ok((page, color, resolution)) = input.recv() {
                    let result = pdfcraft_engine::guard(|| {
                        let &(w, h) = source.sizes.get(page).ok_or("PDF")?;
                        let scale = f32::from(resolution) / w.max(h).max(1.);
                        let mut r = renderer.render(RenderRequest {
                            page,
                            scale,
                            ..Default::default()
                        });
                        if let Some(message) = r.error {
                            return Err(message);
                        }
                        let size = [r.width as usize, r.height as usize];
                        if size.contains(&0)
                            || size[0].saturating_mul(size[1]).saturating_mul(4) != r.rgba.len()
                        {
                            return Err("PDF".into());
                        }
                        color.apply(r.rgba.bytes_mut());
                        Ok(egui::ColorImage::from_rgba_premultiplied(size, &r.rgba))
                    })
                    .map_err(|e| e.to_string())
                    .and_then(|r| r);
                    if tx.send(((page, color, resolution), result)).is_err() {
                        break;
                    }
                    wake.request_repaint();
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            request,
            ready,
            busy: false,
        })
    }
}

#[derive(Default)]
pub(super) struct Preview {
    worker: Option<Worker>,
    cache: HashMap<Key, Result<egui::TextureHandle, String>>,
    last_scroll: Option<f32>,
    page: usize,
    last: Option<(Mode, Vec<usize>)>,
    failed: Option<String>,
}
impl Preview {
    fn poll(&mut self, ctx: &egui::Context, snapshot: &Snapshot) {
        if self.worker.is_none() && self.failed.is_none() {
            match Worker::new(snapshot, ctx) {
                Ok(worker) => self.worker = Some(worker),
                Err(message) => self.failed = Some(message),
            }
        }
        let Some(worker) = &mut self.worker else {
            return;
        };
        if worker.busy {
            match worker.ready.try_recv() {
                Ok((key, result)) => {
                    worker.busy = false;
                    self.cache.insert(
                        key,
                        result.map(|image| {
                            ctx.load_texture("page-preview", image, egui::TextureOptions::LINEAR)
                        }),
                    );
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.failed = Some(tr("预览不可用").into())
                }
                Err(mpsc::TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(80))
                }
            }
        }
    }

    fn tile(&mut self, ui: &egui::Ui, rect: egui::Rect, key: Key) {
        ui.painter().rect_filled(rect, 0., egui::Color32::WHITE);
        if let Some(image) = self.cache.get(&key) {
            match image {
                Ok(tex) => {
                    ui.painter().image(
                        tex.id(),
                        rect,
                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                        egui::Color32::WHITE,
                    );
                }
                Err(_) => {
                    ui.painter_at(rect).text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        tr("预览不可用"),
                        egui::FontId::proportional(12.),
                        egui::Color32::DARK_GRAY,
                    );
                }
            }
        } else {
            // A thumbnail waiting its turn must not look like a blank output page.
            let visible = ui.clip_rect().intersect(rect);
            if visible.width() >= 30. && visible.height() >= 30. {
                egui::Spinner::new()
                    .color(egui::Color32::DARK_GRAY)
                    .paint_at(
                        ui,
                        egui::Rect::from_center_size(visible.center(), egui::vec2(18., 18.)),
                    );
            }
            if let Some(worker) = self.worker.as_mut()
                && !worker.busy
            {
                worker.busy = worker.request.send(key).is_ok();
                if !worker.busy {
                    self.failed = Some(tr("预览不可用").into());
                }
                ui.ctx().request_repaint();
            }
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        snapshot: &Snapshot,
        plan: Option<&Plan>,
        height: f32,
    ) {
        let w = ui.available_width();
        let h = (height - 52.).max(95.);
        let Some(plan) = plan else {
            ui.allocate_ui(egui::vec2(w, h), |ui| {
                ui.centered_and_justified(|ui| ui.weak(tr("选择页码后可预览")));
            });
            return;
        };
        self.poll(ui.ctx(), snapshot);
        if let Some(message) = self.failed.as_ref() {
            ui.weak(message);
            if ui.button(tr("重试")).clicked() {
                *self = Default::default();
            }
            return;
        }
        let reset = self
            .last
            .as_ref()
            .is_none_or(|(mode, pages)| *mode != plan.mode || *pages != plan.pages);
        if reset {
            self.page = if plan.mode == Mode::Long {
                0
            } else {
                plan.pages
                    .iter()
                    .position(|&p| p == snapshot.current())
                    .unwrap_or(0)
            };
            self.last_scroll = None;
            self.last = Some((plan.mode, plan.pages.clone()));
        }
        let mut jump = reset;
        let nav = |ui: &mut egui::Ui, label, icon: &str, enabled| {
            ui.add_enabled(
                enabled,
                egui::Button::new(icon).min_size(egui::vec2(30., 28.)),
            )
            .on_hover_text(tr(label))
            .clicked()
        };
        ui.horizontal(|ui| {
            if nav(ui, "上一页", "‹", self.page > 0) {
                self.page -= 1;
                jump = true;
            }
            let n = plan.pages[self.page] + 1;
            let info = format!(
                "{} / {}",
                tr("第 {n} 页").replace("{n}", &n.to_string()),
                snapshot.count()
            );
            ui.add_sized([w - 78., 28.], egui::Label::new(info));
            if nav(ui, "下一页", "›", self.page + 1 < plan.pages.len()) {
                self.page += 1;
                jump = true;
            }
        });
        let color = if plan.mode == Mode::Pdfs {
            ColorMode::Color
        } else {
            plan.color
        };
        egui::Frame::NONE
            .fill(ui.visuals().faint_bg_color)
            .inner_margin(6.)
            .corner_radius(5.)
            .show(ui, |ui| {
                let width = (w - 12.).max(90.);
                ui.set_width(width);
                if plan.mode != Mode::Long {
                    let page = plan.pages[self.page];
                    let (pw, ph) = snapshot.source.sizes[page];
                    let size = egui::vec2(pw, ph) * (width / pw.max(1.)).min(h / ph.max(1.));
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(width, h), egui::Sense::hover());
                    if self.cache.len() > 8 {
                        self.cache.retain(|key, _| *key == (page, color, SIDE));
                    }
                    self.tile(
                        ui,
                        egui::Rect::from_center_size(rect.center(), size),
                        (page, color, SIDE),
                    );
                    return;
                }
                // Use the very same rounded dimensions, centering and white gaps as
                // the file encoder. Only intersecting pages allocate a texture.
                let Ok((pw, ph)) = snapshot.dimensions(plan) else {
                    return;
                };
                let scale = (width - 12.) / pw.max(1) as f32;
                let mut scroll = egui::ScrollArea::vertical()
                    .id_salt("long-preview")
                    .max_height(h)
                    .auto_shrink([false, false]);
                if jump {
                    let y = plan.pages[..self.page]
                        .iter()
                        .filter_map(|&p| snapshot.page_size(p, plan.dpi).ok())
                        .map(|(_, y)| y + plan.gap)
                        .sum::<u32>();
                    let end = (ph as f32 * scale - h).max(0.);
                    scroll = scroll.vertical_scroll_offset((y as f32 * scale).min(end));
                }
                scroll.show_viewport(ui, |ui, viewport| {
                    let mut top = 0f32;
                    let origin = ui.min_rect().min;
                    let size = egui::vec2(pw as f32, ph as f32) * scale;
                    ui.allocate_space(size);
                    ui.painter().rect_filled(
                        egui::Rect::from_min_size(origin, size),
                        0.,
                        egui::Color32::WHITE,
                    );
                    // Several short pages can share a scroll offset at the bottom.
                    // Keep the explicitly chosen page until the user actually scrolls.
                    let moved = !jump
                        && self
                            .last_scroll
                            .is_some_and(|old| (viewport.top() - old).abs() > 0.1);
                    self.last_scroll = Some(viewport.top());
                    let mut visible = Vec::new();
                    for (i, &page) in plan.pages.iter().enumerate() {
                        let Ok((x, y)) = snapshot.page_size(page, plan.dpi) else {
                            continue;
                        };
                        let page_size = egui::vec2(x as f32, y as f32) * scale;
                        let bottom = top + page_size.y;
                        if top > viewport.bottom() {
                            break;
                        }
                        if bottom > viewport.top() {
                            if moved && top <= viewport.top() + 1. {
                                self.page = i;
                            }
                            let pos = origin + egui::vec2((size.x - page_size.x) / 2., top);
                            visible.push((page, egui::Rect::from_min_size(pos, page_size)));
                        }
                        top = bottom + plan.gap as f32 * scale;
                    }
                    if moved && viewport.bottom() >= size.y - 1. {
                        self.page = plan.pages.len() - 1;
                    }
                    let limit = tile_resolution(visible.len());
                    // Pin visible tiles until the viewport changes. A fixed FIFO can
                    // continuously evict the first page while rendering the last one.
                    if self.cache.len() > 8 || visible.len() > 8 {
                        let keep: HashSet<_> =
                            visible.iter().map(|&(p, _)| (p, color, limit)).collect();
                        self.cache.retain(|key, _| keep.contains(key));
                    }
                    for (page, rect) in visible {
                        self.tile(ui, rect, (page, color, limit));
                    }
                });
            });
    }
}
