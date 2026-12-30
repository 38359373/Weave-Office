use super::Store;
use crate::language::tr;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use eframe::egui;
use pdfcraft_ui_egui::marks::MarksDraft;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

const MAX_FILE: usize = 4 << 20;

// No page selection, replace flag, document path or PDF object references cross documents.
#[derive(Serialize, Deserialize)]
pub(super) struct Style {
    text: String,
    fit: bool,
    size: f64,
    color: [f64; 3],
    opacity: f64,
    rotation: f64,
    behind: bool,
    #[serde(default)]
    tiled: bool,
    offset: [f64; 2],
    scale: f64,
    source: Option<Source>,
}

#[derive(Serialize, Deserialize)]
struct Source {
    name: String,
    page: usize,
    bytes: String,
}

impl Style {
    fn capture(d: &MarksDraft) -> Result<Self, String> {
        let w = &d.wm;
        let source = if d.use_file {
            let (name, bytes) = d.file.as_ref().ok_or(tr("请先选择水印文件"))?;
            if bytes.len() > MAX_FILE {
                return Err(tr("保存样式时水印文件不能超过 4 MB").into());
            }
            let bytes =
                pdfcraft_ui_egui::library_mark_source(name, bytes, d.file_page.saturating_sub(1))?;
            if bytes.len() > MAX_FILE {
                return Err(tr("保存样式时水印文件不能超过 4 MB").into());
            }
            Some(Source {
                name: name.rsplit(['/', '\\']).next().unwrap_or_default().into(),
                page: 1,
                bytes: STANDARD.encode(bytes.as_slice()),
            })
        } else {
            if w.text.trim().is_empty() || w.first_undrawable().is_some() {
                return Err(tr("请先填写可显示的水印文字").into());
            }
            None
        };
        Ok(Self {
            text: if source.is_some() {
                String::new()
            } else {
                w.text.clone()
            },
            fit: d.fit,
            size: w.font_size,
            color: w.color,
            opacity: w.opacity,
            rotation: w.rotation,
            behind: w.behind,
            tiled: w.tiled,
            offset: w.offset,
            scale: w.scale,
            source,
        })
    }

    fn apply(&self, d: &mut MarksDraft) -> Result<(), String> {
        let file = if let Some(source) = &self.source {
            let bytes = STANDARD
                .decode(&source.bytes)
                .ok()
                .filter(|v| !v.is_empty() && v.len() <= MAX_FILE)
                .ok_or(tr("无法读取此水印的图片或 PDF"))?;
            Some((source.name.clone(), Arc::new(bytes)))
        } else {
            None
        };
        d.wm = pdfcraft_engine::Watermark {
            text: self.text.clone(),
            font_size: self.size,
            color: self.color,
            opacity: self.opacity,
            rotation: self.rotation,
            behind: self.behind,
            tiled: self.tiled,
            offset: self.offset,
            scale: self.scale,
            source: None,
        };
        d.fit = self.fit;
        d.use_file = file.is_some();
        d.file = file;
        d.file_page = self.source.as_ref().map_or(1, |s| s.page);
        Ok(())
    }
}

impl Store {
    fn change_style(&mut self, name: &str, style: Option<Style>) -> Result<(), String> {
        let old = match style {
            Some(style) => self.data.styles.insert(name.to_owned(), style),
            None => self.data.styles.remove(name),
        };
        if let Err(e) = self.save() {
            if let Some(old) = old {
                self.data.styles.insert(name.to_owned(), old);
            } else {
                self.data.styles.remove(name);
            }
            return Err(e);
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Controls {
    name: String,
    status: Option<Result<&'static str, String>>,
    confirm: Option<(String, bool)>,
}
impl Controls {
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    pub fn show(&mut self, ui: &mut egui::Ui, d: &mut MarksDraft, store: &mut Store) {
        let mut action = None;
        ui.horizontal_wrapped(|ui| {
            if !store.data.styles.is_empty() {
                egui::ComboBox::from_id_salt("watermark-presets")
                    .selected_text(tr("我的样式"))
                    .width(100.)
                    .show_ui(ui, |ui| {
                        for (name, style) in &store.data.styles {
                            if ui.selectable_label(name == &self.name, name).clicked() {
                                self.name = name.clone();
                                self.confirm = None;
                                self.status = style.apply(d).err().map(Err);
                            }
                        }
                    });
            }
            let suggested = if d.use_file {
                d.file.as_ref().map_or("", |f| &f.0)
            } else {
                d.wm.text.trim().lines().next().unwrap_or("")
            };
            let suggested: String = suggested.chars().take(24).collect();
            if ui
                .add(
                    egui::TextEdit::singleline(&mut self.name)
                        .char_limit(48)
                        .desired_width(140.)
                        .hint_text(if suggested.is_empty() {
                            tr("样式名称")
                        } else {
                            &suggested
                        }),
                )
                .changed()
            {
                self.status = None;
                self.confirm = None;
            }
            let name = if self.name.trim().is_empty() {
                suggested
            } else {
                self.name.trim().to_owned()
            };
            let exists = store.data.styles.contains_key(&name);
            if ui
                .add_enabled(!name.is_empty(), egui::Button::new(tr("保存样式")))
                .clicked()
            {
                if exists {
                    self.confirm = Some((name.clone(), false));
                } else {
                    action = Some((name.clone(), false));
                }
            }
            if exists && ui.button(tr("删除样式")).clicked() {
                self.confirm = Some((name, true));
            }
        });
        if let Some((name, delete)) = self.confirm.clone() {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!(
                    "{}「{name}」",
                    tr(if delete {
                        "确认删除样式"
                    } else {
                        "确认替换样式"
                    })
                ));
                if ui.button(tr("确认")).clicked() {
                    action = Some((name, delete));
                }
                if ui.button(tr("取消")).clicked() {
                    self.confirm = None;
                }
            });
        }
        if let Some((name, delete)) = action {
            self.confirm = None;
            self.status = Some(if delete {
                store.change_style(&name, None).map(|_| {
                    self.name.clear();
                    "样式已删除"
                })
            } else {
                Style::capture(d)
                    .and_then(|style| store.change_style(&name, Some(style)))
                    .map(|_| {
                        self.name = name;
                        "样式已保存到本机"
                    })
            });
        }
        if let Some(status) = &self.status {
            match status {
                Ok(msg) => {
                    ui.small(tr(msg));
                }
                Err(msg) => {
                    ui.colored_label(ui.visuals().error_fg_color, msg);
                }
            }
        }
        if d.use_file {
            ui.small(tr("样式保存在本机，PDF 只保留所选页。素材上限为 4 MB。"));
        }
        ui.add_space(4.);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pdfcraft_ui_egui::marks::{PageRange, Subset};

    #[test]
    fn reusing_a_watermark_keeps_page_selection_and_replace_local_to_the_new_document() {
        let mut source = MarksDraft::default();
        source.wm.text = "样稿\n仅用于内审".into();
        source.wm.font_size = 42.;
        source.wm.color = [0.1, 0.2, 0.3];
        source.wm.opacity = 0.25;
        source.wm.offset = [14., -10.];
        source.wm.rotation = -39.;
        source.wm.behind = true;
        source.wm.tiled = true;
        source.fit = false;
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("tools.json");
        let mut store = Store {
            path: Some(path.clone()),
            ..Default::default()
        };
        store
            .change_style("复核", Some(Style::capture(&source).unwrap()))
            .unwrap();
        let saved = super::super::read_library(&path).unwrap();
        let range = PageRange {
            all: false,
            from: 3,
            to: 5,
            subset: Subset::Odd,
        };
        let mut target = MarksDraft {
            range,
            replace: true,
            preview: Some(4),
            ..Default::default()
        };
        saved.styles["复核"].apply(&mut target).unwrap();
        assert_eq!(target.wm, source.wm);
        let mut legacy = serde_json::to_value(&saved.styles["复核"]).unwrap();
        legacy.as_object_mut().unwrap().remove("tiled");
        assert!(!serde_json::from_value::<Style>(legacy).unwrap().tiled);
        assert_eq!(target.range, range);
        assert!(target.replace);
        assert_eq!(target.preview, Some(4));
        store.change_style("复核", None).unwrap();
        assert!(super::super::read_library(&path).unwrap().styles.is_empty());
    }

    #[test]
    fn file_styles_store_bytes_without_leaking_the_path_or_unrelated_text() {
        let mut draft = MarksDraft {
            use_file: true,
            file_page: 2,
            ..Default::default()
        };
        draft.wm.text = "unused draft".into();
        assert!(Style::capture(&draft).is_err());
        let data = pdfcraft_engine::Session::new()
            .create_blank(100., 120., 2)
            .unwrap();
        draft.file = Some(("/secret/directory/logo.pdf".into(), data.clone()));
        let style = Style::capture(&draft).unwrap();
        let json = serde_json::to_string(&style).unwrap();
        assert!(!json.contains("secret") && !json.contains("unused"));
        let mut fresh = MarksDraft::default();
        style.apply(&mut fresh).unwrap();
        assert!(fresh.use_file);
        assert_eq!(fresh.file_page, 1);
        let (name, bytes) = fresh.file.unwrap();
        assert_eq!(name, "logo.pdf");
        let mut session = pdfcraft_engine::Session::new();
        let id = session.open(&name, None, bytes, None).unwrap();
        assert_eq!(session.get(id).unwrap().info.pages.len(), 1);
        draft.file_page = 3;
        assert!(Style::capture(&draft).is_err());
        draft.file = Some(("huge.png".into(), Arc::new(vec![1; MAX_FILE + 1])));
        assert!(Style::capture(&draft).is_err());
    }
}
