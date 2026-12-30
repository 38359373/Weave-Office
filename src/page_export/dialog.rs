use super::*;
use crate::{
    dialog::{self, ButtonKind},
    file_dialog::{FileDialog, FileDialogMode, FileDialogOptions, FileDialogResult},
    host::Host,
    language,
};
use eframe::egui;
use std::{
    thread::{self, JoinHandle},
    time::Duration,
};
use weave_workspace::TabId;

const WIDE: f32 = 688.;

#[derive(Clone, Copy, PartialEq)]
enum Selection {
    All,
    Current,
    Custom,
}

struct Work {
    progress: Progress,
    count: usize,
    handle: JoinHandle<Result<Staged, String>>,
    output: PathBuf,
}

pub(crate) struct PageDialog {
    snapshot: Snapshot,
    title: String,
    directory: Option<PathBuf>,
    stem: String,
    mode: Mode,
    selection: Selection,
    range: String,
    dpi: u32,
    gap: u32,
    format: ImageFormat,
    color: ColorMode,
    preview: preview::Preview,
    preview_only: bool,
    picker: Option<FileDialog>,
    work: Option<Work>,
    result: Option<(PathBuf, usize)>,
    error: Option<String>,
}

impl PageDialog {
    pub fn new(host: &mut Host, id: TabId, mode: Mode) -> Result<Self, String> {
        let tab = host.workspace.tab(id).ok_or("标签不存在")?;
        let title = tab.title.clone();
        let directory = tab
            .path
            .as_deref()
            .or(host.origin(id))
            .and_then(Path::parent)
            .map(Path::to_owned);
        let stem = Path::new(&title)
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let snapshot =
            Snapshot::capture(&mut host.documents.get_mut(&id).ok_or("标签不存在")?.editor)?;
        let range = (snapshot.current() + 1).to_string();
        let selection = if snapshot.count() > MAX_PAGES {
            Selection::Current
        } else {
            Selection::All
        };
        Ok(Self {
            snapshot,
            title,
            directory,
            stem,
            mode,
            selection,
            range,
            dpi: 144,
            gap: 0,
            format: ImageFormat::Png,
            color: ColorMode::Color,
            preview: Default::default(),
            preview_only: false,
            picker: None,
            work: None,
            result: None,
            error: None,
        })
    }

    pub fn can_close(&self) -> bool {
        self.work.is_none()
    }

    fn plan(&self) -> Result<Plan, String> {
        let pages = match self.selection {
            Selection::All if self.snapshot.count() > MAX_PAGES => {
                return Err(tr("页码范围无效，单次最多导出 10000 页").into());
            }
            Selection::All => (0..self.snapshot.count()).collect(),
            Selection::Current => vec![self.snapshot.current()],
            Selection::Custom => page_range(&self.range, self.snapshot.count())?,
        };
        let plan = Plan {
            mode: self.mode,
            format: self.format,
            pages,
            dpi: self.dpi,
            gap: self.gap,
            color: self.color,
        };
        self.snapshot.check(&plan)?;
        if self.mode != Mode::Long
            && (self.stem.trim().is_empty()
                || self.stem.contains(['/', '\\'])
                || matches!(self.stem.trim(), "." | ".."))
        {
            return Err(tr("请选择有效的导出文件夹和文件名").into());
        }
        Ok(plan)
    }

    fn choose(&mut self, plan: &Plan) {
        self.error = None;
        let mut options = FileDialogOptions {
            directory: self.directory.clone(),
            title: tr("选择导出文件夹").into(),
            ..Default::default()
        };
        let mode = if plan.mode == Mode::Long {
            let ext = plan.extension();
            options.title = tr("导出长图").into();
            options.file_name = format!(
                "{}-{}.{ext}",
                Path::new(&self.title)
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy(),
                tr("长图")
            );
            options.filters = vec![(
                ext.to_uppercase(),
                if ext == "jpg" {
                    vec!["jpg".into(), "jpeg".into()]
                } else {
                    vec![ext.into()]
                },
            )];
            FileDialogMode::Save
        } else {
            FileDialogMode::Folder
        };
        self.picker = Some(FileDialog::new(mode, options));
    }

    fn start(&mut self, path: PathBuf) -> Result<(), String> {
        let plan = self.plan()?;
        // A retry after a collision should start in the chosen folder, even
        // when the source document is on another drive.
        self.directory = if plan.mode == Mode::Long {
            path.parent().map(Path::to_owned)
        } else {
            Some(path.clone())
        };
        let snapshot = self.snapshot.clone();
        let stem = self.stem.trim().to_owned();
        let output = path.clone();
        let count = plan.pages.len();
        let progress = Progress::default();
        let update = progress.clone();
        let lang = language::current();
        let handle = thread::Builder::new()
            .name("page-export".into())
            .spawn(move || {
                language::set_current(lang);
                snapshot.prepare(&plan, &path, &stem, &update)
            })
            .map_err(err)?;
        self.work = Some(Work {
            progress,
            count,
            handle,
            output,
        });
        Ok(())
    }

    fn poll(&mut self, host: &Host) {
        if self.work.as_ref().is_some_and(|w| w.handle.is_finished())
            && let Some(work) = self.work.take()
        {
            let outcome = work
                .handle
                .join()
                .unwrap_or_else(|_| Err(tr("无法完成导出，请重试").into()));
            if work.progress.check().is_err() {
                self.error = None;
                return;
            }
            match outcome.and_then(|staged| {
                let count = staged.files.len();
                host.publish_pages(staged).map(|()| count)
            }) {
                Ok(count) => self.result = Some((work.output, count)),
                Err(error) => self.error = Some(error),
            }
        }
    }

    fn options(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            for (mode, label) in [
                (Mode::Long, "合成长图"),
                (Mode::Images, "逐页图片"),
                (Mode::Pdfs, "逐页 PDF"),
            ] {
                if ui
                    .selectable_value(&mut self.mode, mode, tr(label))
                    .changed()
                    && mode == Mode::Long
                    && self.format == ImageFormat::Tiff
                {
                    self.format = ImageFormat::Png;
                }
            }
        });
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.radio_value(&mut self.selection, Selection::All, tr("全部页面"));
            ui.radio_value(
                &mut self.selection,
                Selection::Current,
                format!("{} ({})", tr("当前页"), self.snapshot.current() + 1),
            );
            ui.radio_value(&mut self.selection, Selection::Custom, tr("指定页码"));
        });
        if self.selection == Selection::Custom {
            ui.add(
                egui::TextEdit::singleline(&mut self.range)
                    .desired_width(f32::INFINITY)
                    .hint_text("1-3, 5")
                    .char_limit(4096),
            );
        }
        if self.mode != Mode::Pdfs {
            ui.horizontal_wrapped(|ui| {
                ui.label(tr("图片格式"));
                ui.selectable_value(&mut self.format, ImageFormat::Png, "PNG");
                let jpeg = matches!(self.format, ImageFormat::Jpeg { .. });
                if ui.selectable_label(jpeg, "JPG").clicked() && !jpeg {
                    self.format = ImageFormat::Jpeg { quality: 92 };
                }
                if self.mode == Mode::Images {
                    ui.selectable_value(&mut self.format, ImageFormat::Tiff, "TIFF");
                }
            });
            if let ImageFormat::Jpeg { quality } = &mut self.format {
                ui.horizontal_wrapped(|ui| {
                    ui.label(tr("图片质量"));
                    crate::theme::slider(ui, egui::Slider::new(quality, 10..=100).suffix("%"));
                });
            }
            ui.horizontal_wrapped(|ui| {
                ui.label(tr("分辨率"));
                egui::ComboBox::from_id_salt("page-dpi")
                    .selected_text(format!("{} dpi", self.dpi))
                    .show_ui(ui, |ui| {
                        for dpi in [72, 96, 144, 200, 300] {
                            ui.selectable_value(&mut self.dpi, dpi, format!("{dpi} dpi"));
                        }
                    });
                if self.mode == Mode::Long {
                    ui.label(tr("页间距"));
                    ui.add(
                        egui::DragValue::new(&mut self.gap)
                            .range(0..=128)
                            .suffix(" px"),
                    );
                }
            });
        }
        if self.mode != Mode::Pdfs {
            ui.horizontal_wrapped(|ui| {
                ui.label(tr("输出颜色"));
                ui.selectable_value(&mut self.color, ColorMode::Color, tr("彩色"));
                ui.selectable_value(&mut self.color, ColorMode::Gray, tr("灰度"));
                ui.selectable_value(&mut self.color, ColorMode::BlackWhite, tr("黑白"));
            });
        }
        if self.mode != Mode::Long {
            ui.horizontal(|ui| {
                ui.label(tr("文件名前缀"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.stem)
                        .desired_width(f32::INFINITY)
                        .char_limit(160),
                );
            });
        }
    }

    fn show_options(&mut self, ui: &mut egui::Ui, height: f32) -> Result<Plan, String> {
        egui::ScrollArea::vertical()
            .id_salt("page-options")
            .max_height(height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let previous = self
                    .error
                    .as_ref()
                    .map(|_| (self.stem.clone(), self.plan()));
                self.options(ui);
                let plan = self.plan();
                if previous.is_some_and(|(stem, prior)| stem != self.stem || plan != prior) {
                    self.error = None;
                }
                let plan = plan?;
                ui.separator();
                if self.mode == Mode::Long {
                    if let Ok((w, h)) = self.snapshot.dimensions(&plan) {
                        dialog::body(
                            ui,
                            &format!(
                                "{} · {w} × {h} px",
                                tr("共 {n} 页").replace("{n}", &plan.pages.len().to_string())
                            ),
                        );
                    }
                } else if let Some(first) = plan.pages.first() {
                    let digits = self.snapshot.count().to_string().len().max(3);
                    dialog::body(
                        ui,
                        &format!(
                            "{} · {}-{:0digits$}.{}",
                            tr("共 {n} 页").replace("{n}", &plan.pages.len().to_string()),
                            self.stem,
                            first + 1,
                            plan.extension()
                        ),
                    );
                }
                Ok(plan)
            })
            .inner
    }

    fn settings_and_preview(
        &mut self,
        ui: &mut egui::Ui,
        width: f32,
        height: f32,
    ) -> Result<Plan, String> {
        if width >= WIDE {
            return ui
                .horizontal_top(|ui| {
                    let plan = ui
                        .vertical(|ui| {
                            ui.set_width(width - 310.);
                            self.show_options(ui, height)
                        })
                        .inner;
                    ui.add_space(12.);
                    ui.vertical(|ui| {
                        ui.set_width(276.);
                        self.preview
                            .show(ui, &self.snapshot, plan.as_ref().ok(), height);
                    });
                    plan
                })
                .inner;
        }
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.preview_only, false, tr("设置"));
            ui.selectable_value(&mut self.preview_only, true, tr("预览"));
        });
        if self.preview_only {
            let plan = self.plan();
            self.preview
                .show(ui, &self.snapshot, plan.as_ref().ok(), height);
            plan
        } else {
            self.show_options(ui, height)
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, host: &Host) -> bool {
        self.poll(host);
        if let Some(picker) = &mut self.picker {
            if let Some(choice) = picker.show(ctx) {
                self.picker = None;
                if let FileDialogResult::Selected(paths) = choice
                    && let Some(path) = paths.into_iter().next()
                    && let Err(error) = self.start(path)
                {
                    self.error = Some(error);
                }
            }
            return false;
        }
        let mut close = false;
        let esc = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        egui::Modal::new(egui::Id::unique("weave-page-export"))
            .frame(dialog::frame(ctx))
            .show(ctx, |ui| {
                dialog::prepare(ui);
                if let Some((path, n)) = &self.result {
                    dialog::header(ui, "导出完成");
                    dialog::body(ui, &tr("已生成 {n} 个文件").replace("{n}", &n.to_string()));
                    ui.add(
                        egui::Label::new(path.display().to_string())
                            .wrap()
                            .selectable(true),
                    );
                    dialog::footer(ui, |ui| {
                        close = esc || dialog::button(ui, "完成", ButtonKind::Primary).clicked();
                        if dialog::button(ui, "复制路径", ButtonKind::Secondary).clicked() {
                            ctx.copy_text(path.display().to_string());
                        }
                    });
                    return;
                }
                let width = (ctx.content_rect().width() - 76.).clamp(252., 746.);
                let wide = width >= WIDE;
                if self.work.is_none() {
                    ui.set_width(if wide { width } else { width.min(440.) });
                }
                dialog::header(ui, "导出页面");
                ui.add(
                    egui::Label::new(format!(
                        "{} · {}",
                        self.title,
                        tr("共 {n} 页").replace("{n}", &self.snapshot.count().to_string())
                    ))
                    .truncate(),
                );
                if let Some(work) = &self.work {
                    let done = work.progress.completed();
                    ui.add(
                        egui::ProgressBar::new(done as f32 / work.count as f32)
                            .text(format!("{done} / {}", work.count)),
                    );
                    dialog::footer(ui, |ui| {
                        if work.progress.check().is_err() {
                            ui.label(tr("正在取消…"));
                        } else if esc || dialog::button(ui, "取消", ButtonKind::Secondary).clicked()
                        {
                            work.progress.cancel();
                        }
                    });
                    ctx.request_repaint_after(Duration::from_millis(70));
                    return;
                }
                let height = (ctx.content_rect().height() - if wide { 230. } else { 275. })
                    .clamp(115., 388.);
                // Keep failures visible outside the scrolling options on both tabs.
                // Preview, validation and the save action all use this frame's settings.
                let plan = self.settings_and_preview(ui, width, height);
                if let Some(message) = plan.as_ref().err().or(self.error.as_ref()) {
                    let summary = message.split_once('\n').map(|(reason, path)| {
                        let name = Path::new(path)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or(path);
                        format!("{reason} · {name}")
                    });
                    let label = egui::RichText::new(summary.as_deref().unwrap_or(message))
                        .color(ui.visuals().error_fg_color);
                    ui.add(egui::Label::new(label).truncate())
                        .on_hover_text(message);
                }
                dialog::footer(ui, |ui| {
                    let label = if self.mode == Mode::Long {
                        "保存长图…"
                    } else {
                        "选择文件夹…"
                    };
                    if ui
                        .add_enabled_ui(plan.is_ok(), |ui| {
                            dialog::button(ui, label, ButtonKind::Primary)
                        })
                        .inner
                        .clicked()
                        && let Ok(plan) = plan
                    {
                        self.choose(&plan);
                        ctx.request_repaint();
                    }
                    close = esc || dialog::button(ui, "取消", ButtonKind::Secondary).clicked();
                });
            });
        close
    }
}

impl Drop for PageDialog {
    fn drop(&mut self) {
        if let Some(work) = self.work.take() {
            work.progress.cancel();
            let _ = work.handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn finish(dialog: &mut PageDialog, host: &Host) {
        let start = Instant::now();
        while dialog.work.is_some() {
            assert!(
                start.elapsed() < Duration::from_secs(30),
                "page worker stalled"
            );
            dialog.poll(host);
            thread::sleep(Duration::from_millis(5));
        }
        assert!(dialog.can_close());
    }

    #[test]
    fn workers_publish_a_complete_selection_and_cancel_without_partial_files() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("报价.pdf");
        let data = Session::new().create_blank(90., 120., 3).unwrap();
        fs::write(&source, data.as_slice()).unwrap();
        let mut host = Host::default();
        let id = host.open(&source).unwrap();
        let mut dialog = PageDialog::new(&mut host, id, Mode::Images).unwrap();
        dialog.selection = Selection::Custom;
        dialog.range = "1，3".into();
        dialog.format = ImageFormat::Tiff;
        dialog.start(dir.path().into()).unwrap();
        assert!(!dialog.can_close());
        // Even if the worker finishes first, cancellation before publication wins.
        dialog.work.as_ref().unwrap().progress.cancel();
        finish(&mut dialog, &host);
        assert!(dialog.result.is_none() && dialog.error.is_none());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);

        dialog.start(dir.path().into()).unwrap();
        finish(&mut dialog, &host);
        assert_eq!(
            dialog.result.as_ref().map(|x| x.1),
            Some(2),
            "{:?}",
            dialog.error
        );
        assert!(!dir.path().join("报价-002.tiff").exists());
        let plan = dialog.plan().unwrap();
        for n in [1, 3] {
            let page = dir.path().join(format!("报价-{n:03}.{}", plan.extension()));
            let data = fs::read(page).unwrap();
            assert!(data.starts_with(b"II") || data.starts_with(b"MM"));
        }

        let mut blocked = PageDialog::new(&mut host, id, Mode::Images).unwrap();
        blocked.format = ImageFormat::Tiff;
        blocked.directory = None;
        blocked.start(dir.path().into()).unwrap();
        finish(&mut blocked, &host);
        assert!(blocked.error.is_some() && blocked.result.is_none());
        assert_eq!(blocked.directory.as_deref(), Some(dir.path()));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
        assert_eq!(fs::read(&source).unwrap(), data.as_slice());

        let mut output = PageDialog::new(&mut host, id, Mode::Long).unwrap();
        output.selection = Selection::Current;
        let path = dir.path().join("current.png");
        output.start(path.clone()).unwrap();
        finish(&mut output, &host);
        assert_eq!(output.result, Some((path.clone(), 1)));
        assert_eq!(image::image_dimensions(path).unwrap(), (180, 240));
    }
}
