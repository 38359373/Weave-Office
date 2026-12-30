//! Small hosted pickers for a mark used on the current page. Full form-
//! filling and the built-in stamp catalog remain available from the footer.
use super::{Mode, PdfCraftApp, QuickTool, theme, widgets};

impl PdfCraftApp {
    /// Import only on the active picker or the image/photo signature pad.
    /// The host still owns ordinary document drops.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn hosted_drop_marks(&mut self, raw: &mut egui::RawInput) {
        let Some(file) = raw.dropped_files.first() else { return };
        if !self.modal_open()
            && let Some(picker) = self.host_picker
        {
            let path = file.path().to_path_buf();
            let ext = path.extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
            match picker {
                "sign" if matches!(ext.as_str(), "png" | "jpg" | "jpeg") => {
                    self.host_picker = None;
                    self.create_personal_signature();
                }
                "stamp" if path.is_absolute() && crate::stamps_ui::IMPORT_EXTENSIONS.contains(&ext.as_str()) => {
                    self.host_picker = None;
                    raw.dropped_files.clear();
                    self.read_stamp_path(path);
                    return;
                }
                _ => return,
            }
        }
        raw.dropped_files = self.drop_on_signature_pad(std::mem::take(&mut raw.dropped_files));
    }

    pub(super) fn host_picker_keys(&mut self, ctx: &egui::Context) -> bool {
        if self.modal_open() || self.palette_open {
            self.host_picker = None;
            return false;
        }
        if self.host_picker.is_some() {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                self.host_picker = None;
            }
            return true;
        }
        if matches!(
            self.quick_tool,
            QuickTool::Stamp(_)
                | QuickTool::CustomStamp(_)
                | QuickTool::Fill(crate::fill_sign::FillTool::Signature | crate::fill_sign::FillTool::Initials)
        ) && !ctx.egui_wants_keyboard_input()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.quick_tool = QuickTool::Select;
            self.placement_signature = None;
            self.one_time_stamp = None;
            self.toast = None;
            return true;
        }
        false
    }

    pub(super) fn host_mark_picker(&mut self, ui: &egui::Ui) {
        let Some(picker) = self.host_picker else { return };
        if self.combine_showing() || self.modal_open() {
            self.host_picker = None;
            return;
        }
        let ctx = ui.ctx().clone();
        let t = theme::Tokens::get(&ctx);
        let width = (ctx.content_rect().width() - 44.).clamp(210., 284.);
        let anchor = self.host_picker_anchor.unwrap_or_else(|| egui::Rect::from_min_size(ui.max_rect().left_top(), egui::Vec2::ZERO));
        let height = (ctx.content_rect().bottom() - anchor.bottom() - 100.).clamp(112., 390.);
        let mut open = true;
        let mut done = false;
        let mut more = false;
        let sign = picker == "sign";
        egui::Popup::new(egui::Id::unique("pdf-mark-picker"), ctx.clone(), anchor, ui.layer_id())
            .open_bool(&mut open)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .width(width)
            .show(|ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 5.;
                egui::ScrollArea::vertical().id_salt(picker).max_height(height).auto_shrink([false, true]).show(ui, |ui| {
                    if sign {
                        if let Some(cmd) = crate::fill_sign::personal_entries(ui, self, &t) {
                            self.run_command(cmd);
                        }
                        done = self.dialog.is_some() || matches!(self.quick_tool, QuickTool::Fill(_));
                    } else {
                        done = crate::stamps_ui::palette_section(self, ui, &t);
                    }
                });
                ui.separator();
                let (icon, label) = if sign { ("pencil", tl!("Fill & Sign")) } else { ("stamp", tl!("All stamps")) };
                more = widgets::ghost_button(ui, icon, label).clicked();
            });
        if done || more || !open {
            self.host_picker = None;
            self.signature_remove = None;
            self.stamp_remove = None;
        }
        if more {
            self.switch_mode(if sign { Mode::Sign } else { Mode::AllTools }, true);
            if !sign {
                self.select_tool("stamp");
            }
        }
    }
}
