use super::{Store, preview::Preview, styles};
use crate::language::tr;
use eframe::egui;
use pdfcraft_engine::{Document, Edit, MarkKind};
use pdfcraft_ui_egui::marks::{self, Action, MarksDraft, Subset};

#[derive(Default)]
pub(super) struct WatermarkDialog {
    styles: styles::Controls,
    preview: Preview,
    epoch: Option<u64>,
    remove: bool,
    show_preview: bool,
    scope: Scope,
    custom: marks::PageRange,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Scope {
    #[default]
    All,
    Current,
    Custom,
}

impl WatermarkDialog {
    fn controls(
        &mut self,
        ui: &mut egui::Ui,
        d: &mut MarksDraft,
        count: usize,
        current: usize,
        has_marks: bool,
    ) -> bool {
        let mut browse = false;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut d.use_file, false, tr("文字水印"));
            ui.selectable_value(&mut d.use_file, true, tr("图片或 PDF"));
        });
        let w = &mut d.wm;
        if d.use_file {
            ui.horizontal_wrapped(|ui| {
                browse = ui.button(tr("选择文件")).clicked();
                if let Some((name, bytes)) = &d.file {
                    ui.add(egui::Label::new(name).truncate())
                        .on_hover_text(name);
                    if bytes.starts_with(b"%PDF") {
                        ui.label(tr("使用第"));
                        ui.add(
                            egui::DragValue::new(&mut d.file_page)
                                .range(1..=9999)
                                .suffix(tr(" 页")),
                        );
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(tr(if w.tiled {
                    "相对单格大小"
                } else {
                    "相对页面大小"
                }));
                percent(ui, &mut w.scale, 5);
            });
        } else {
            ui.add(
                egui::TextEdit::multiline(&mut w.text)
                    .id_salt("wm-text")
                    .desired_rows(2)
                    .desired_width(f32::INFINITY)
                    .char_limit(4096)
                    .hint_text(tr("输入水印文字")),
            );
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(
                    &mut d.fit,
                    tr(if w.tiled {
                        "适合单格"
                    } else {
                        "适合页面"
                    }),
                );
                if w.font_size == 0. {
                    w.font_size = 72.;
                }
                ui.add_enabled(
                    !d.fit,
                    egui::DragValue::new(&mut w.font_size)
                        .range(6.0..=300.)
                        .suffix(" pt"),
                );
                ui.label(tr("颜色"));
                let mut rgb = w.color.map(|v| (v * 255.).round() as u8);
                if ui.color_edit_button_srgb(&mut rgb).changed() {
                    w.color = rgb.map(|v| f64::from(v) / 255.);
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("旋转"));
            for angle in [-45., 0., 45.] {
                ui.selectable_value(&mut w.rotation, angle, format!("{angle}°"));
            }
            ui.add(
                egui::DragValue::new(&mut w.rotation)
                    .range(-180.0..=180.)
                    .suffix("°"),
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("不透明度"));
            percent(ui, &mut w.opacity, 0);
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("位置"));
            ui.radio_value(&mut w.behind, false, tr("正文上方"));
            ui.radio_value(&mut w.behind, true, tr("正文下方"));
            ui.checkbox(&mut w.tiled, tr("平铺水印"));
        });
        ui.horizontal_wrapped(|ui| {
            for (i, key) in ["水平偏移", "垂直偏移"].iter().enumerate() {
                ui.label(tr(key));
                ui.add(
                    egui::DragValue::new(&mut w.offset[i])
                        .range(-20000.0..=20000.)
                        .suffix(" pt"),
                );
            }
        });
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("应用范围"));
            for (mode, label) in [
                (Scope::All, "全部页面"),
                (Scope::Current, "当前页"),
                (Scope::Custom, "指定范围"),
            ] {
                if ui
                    .selectable_value(&mut self.scope, mode, tr(label))
                    .changed()
                {
                    d.range = match mode {
                        Scope::All => marks::PageRange::default(),
                        Scope::Current => marks::PageRange {
                            all: false,
                            from: current + 1,
                            to: current + 1,
                            subset: Subset::All,
                        },
                        Scope::Custom => self.custom,
                    };
                    d.preview = None;
                }
            }
        });
        if self.scope != Scope::Current {
            ui.horizontal_wrapped(|ui| {
                if self.scope == Scope::Custom {
                    ui.add(egui::DragValue::new(&mut d.range.from).range(1..=count));
                    ui.label(tr("至"));
                    ui.add(egui::DragValue::new(&mut d.range.to).range(1..=count));
                }
                let choices = [
                    (Subset::All, "全部"),
                    (Subset::Odd, "仅奇数页"),
                    (Subset::Even, "仅偶数页"),
                ];
                let name = choices
                    .iter()
                    .find(|(k, _)| *k == d.range.subset)
                    .map_or("全部", |v| v.1);
                egui::ComboBox::from_id_salt("wm-subset")
                    .selected_text(tr(name))
                    .show_ui(ui, |ui| {
                        for (choice, name) in choices {
                            ui.selectable_value(&mut d.range.subset, choice, tr(name));
                        }
                    });
            });
            if self.scope == Scope::Custom {
                self.custom = d.range;
            }
        }
        if has_marks {
            ui.checkbox(&mut d.replace, tr("替换所选页面上的已有水印"));
        }
        browse
    }
}

fn percent(ui: &mut egui::Ui, value: &mut f64, min: u8) {
    let mut pct = *value * 100.;
    if crate::theme::slider(
        ui,
        egui::Slider::new(&mut pct, f64::from(min)..=100.)
            .fixed_decimals(0)
            .suffix("%"),
    )
    .changed()
    {
        *value = pct / 100.;
    }
}

impl WatermarkDialog {
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        d: &mut MarksDraft,
        doc: &Document,
        current: usize,
        epoch: u64,
        store: &mut Store,
    ) -> Action {
        if self.epoch != Some(epoch) {
            self.epoch = Some(epoch);
            self.remove = false;
            self.show_preview = false;
            self.styles.reset();
            self.scope = if d.range.all {
                Scope::All
            } else {
                Scope::Custom
            };
            self.custom = marks::PageRange {
                all: false,
                to: d.range.to.min(doc.info.pages.len()),
                ..d.range
            };
            if self.scope == Scope::Custom {
                d.range = self.custom;
            }
            self.preview = Default::default();
        }
        let count = doc.info.pages.len();
        if count == 0 {
            return Action::Cancel;
        }
        let current = current.min(count - 1);
        let has_marks = doc.marks().contains(&MarkKind::Watermark);
        let available = ui.ctx().content_rect().size();
        let width = (available.x - 76.).clamp(268., 826.);
        let height = (available.y - 206.).clamp(150., 466.);
        let wide = width >= 645.;
        let left = if wide {
            (width * 0.52).clamp(363., 440.)
        } else {
            width
        };
        ui.set_width(width);
        let dark = ui.visuals().dark_mode;
        ui.visuals_mut().selection.bg_fill = if dark {
            egui::Color32::from_rgb(33, 63, 104)
        } else {
            egui::Color32::from_rgb(222, 235, 255)
        };
        ui.visuals_mut().selection.stroke.color = ui.visuals().text_color();
        let mut action = Action::Idle;
        ui.horizontal_wrapped(|ui| {
            ui.heading(tr("水印"));
            if !wide {
                ui.selectable_value(&mut self.show_preview, false, tr("设置"));
                ui.selectable_value(&mut self.show_preview, true, tr("预览"));
            }
        });
        ui.add_space(6.);
        let mut ready = false;
        let mut msg = None;
        let mut n = 0;
        ui.horizontal_top(|ui| {
            if wide || !self.show_preview {
                ui.allocate_ui_with_layout(
                    egui::vec2(left, height),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("wm-controls")
                            .max_height(height)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing = egui::vec2(6., 6.);
                                self.styles.show(ui, d, store);
                                ui.separator();
                                if self.controls(ui, d, count, current, has_marks) {
                                    action = Action::Browse;
                                }
                            });
                    },
                );
            }
            let pages = d.range.pages(count);
            n = pages.len();
            let index = pages
                .iter()
                .position(|&i| i == d.preview.unwrap_or(current))
                .unwrap_or(0);
            let page = pages.get(index).copied().unwrap_or(current);
            if n == 0 {
                msg = Some(tr("所选范围内没有页面").to_owned());
            } else if !d.use_file
                && let Some(ch) = d.wm.first_undrawable()
            {
                msg = Some(format!("{}「{ch}」", tr("当前字体无法显示")));
            }
            let has_content = if d.use_file {
                d.file.is_some()
            } else {
                !d.wm.text.trim().is_empty()
            };
            let edit = (msg.is_none() && has_content).then(|| {
                let mut edit = marks::edit(d, MarkKind::Watermark, count);
                if let Edit::AddWatermark { pages, .. } = &mut edit {
                    *pages = vec![page];
                }
                edit
            });
            let fresh = self.preview.refresh(ui.ctx(), doc, page, edit);
            if fresh && let Some(error) = &self.preview.error {
                msg = Some(error.clone());
            }
            ready = msg.is_none() && has_content;
            if wide || self.show_preview {
                let w = if wide { width - left - 14. } else { width };
                ui.allocate_ui_with_layout(
                    egui::vec2(w, height),
                    egui::Layout::top_down(egui::Align::Center),
                    |ui| {
                        ui.set_width(w);
                        let (r, _) = ui
                            .allocate_exact_size(egui::vec2(w, height - 42.), egui::Sense::hover());
                        ui.painter().rect_filled(r, 5., ui.visuals().faint_bg_color);
                        if let Some(tex) = &self.preview.texture {
                            let size = tex.size_vec2();
                            let k = ((r.width() - 16.) / size.x).min((r.height() - 16.) / size.y);
                            let rect = egui::Rect::from_center_size(r.center(), size * k);
                            ui.painter().rect_filled(rect, 1., egui::Color32::WHITE);
                            ui.painter().image(
                                tex.id(),
                                rect,
                                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                                egui::Color32::WHITE,
                            );
                            ui.painter().rect_stroke(
                                rect,
                                1.,
                                ui.visuals().widgets.noninteractive.bg_stroke,
                                egui::StrokeKind::Outside,
                            );
                        }
                        ui.horizontal(|ui| {
                            ui.add_space(((w - 182.) / 2.).max(0.));
                            if ui
                                .add_enabled(index > 0, egui::Button::new("‹"))
                                .on_hover_text(tr("上一页"))
                                .clicked()
                            {
                                d.preview = pages.get(index - 1).copied();
                            }
                            ui.label(format!("{}  {} / {count}", tr("预览"), page + 1));
                            if ui
                                .add_enabled(index + 1 < n, egui::Button::new("›"))
                                .on_hover_text(tr("下一页"))
                                .clicked()
                            {
                                d.preview = pages.get(index + 1).copied();
                            }
                            if !fresh {
                                ui.spinner();
                            }
                        });
                    },
                );
            }
        });
        ui.add_space(6.);
        if let Some(e) = msg {
            ui.add(
                egui::Label::new(egui::RichText::new(&e).color(ui.visuals().error_fg_color))
                    .truncate(),
            )
            .on_hover_text(e);
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if self.remove {
                ui.label(tr("移除此文档中由编辑器添加的所有水印？"));
                if ui.button(tr("确认移除")).clicked() {
                    action = Action::Remove;
                }
                if ui.button(tr("取消")).clicked() {
                    self.remove = false;
                }
                return;
            }
            if has_marks && ui.button(tr("移除全部水印")).clicked() {
                self.remove = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = tr("应用到 {n} 页").replace("{n}", &n.to_string());
                if ui
                    .add_enabled(
                        ready,
                        egui::Button::new(egui::RichText::new(label).color(egui::Color32::WHITE))
                            .fill(egui::Color32::from_rgb(36, 97, 189)),
                    )
                    .clicked()
                {
                    action = Action::Apply;
                }
                if ui.button(tr("取消")).clicked() {
                    action = Action::Cancel;
                }
            });
        });
        action
    }
}
