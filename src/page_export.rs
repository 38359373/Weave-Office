//! Page images and single-page PDF files for all hosted paged editors.
//! Capture the working document once. Render in a worker, stage beside the destination,
//! then publish under the same live path guard that protects the other host exports.
use crate::{
    editor::Editor,
    language::tr,
    output::{self, PdfPurpose},
};
use pdfcraft_engine::{
    Session,
    export::{ExportSource, ImageFormat, encode_image, encode_jpeg},
};
use pdfcraft_render::{PageRenderer, RenderRequest, device_pixels, effective_scale};
use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

mod dialog;
mod preview;
pub(crate) use dialog::PageDialog;

const MAX_PAGES: usize = 10_000;
const TOO_LARGE: &str = "长图尺寸过大，请降低分辨率、缩小页码范围或改用逐页导出。";
const CANCELLED: &str = "已取消导出";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Long,
    Images,
    Pdfs,
}

#[derive(Clone)]
pub struct Snapshot {
    source: ExportSource,
    original: Arc<Vec<u8>>,
    password: Option<String>,
    can_copy: bool,
    can_assemble: bool,
    current: usize,
}

impl Snapshot {
    pub fn capture(editor: &mut Editor) -> Result<Self, String> {
        editor.flush()?;
        let current = match editor {
            Editor::Pdf(app) => {
                let (index, id) = app.active_ids().ok_or("没有打开的 PDF")?;
                let doc = app.session.get(id).ok_or("没有打开的 PDF")?;
                return Self::from_doc(doc, app.views.get(index).map_or(0, |v| v.current));
            }
            Editor::Word(app) => app.canvas.viewed_page.unwrap_or_else(|| {
                let layout = app.session.layout();
                app.session.current_pages(&layout).0
            }),
            Editor::Slides(app) => {
                app.session
                    .active()
                    .ok_or("没有打开的演示文稿")?
                    .selection
                    .slide
            }
            _ => return Err(tr("此文件不支持所选导出格式").into()),
        };
        let bytes = output::pdf_bytes(editor, PdfPurpose::Export)?;
        Self::from_pdf(bytes, current)
    }

    pub fn from_pdf(bytes: Vec<u8>, current: usize) -> Result<Self, String> {
        let mut session = Session::new();
        let id = session
            .open("export.pdf", None, Arc::new(bytes), None)
            .map_err(err)?;
        Self::from_doc(session.get(id).ok_or("没有打开的 PDF")?, current)
    }

    fn from_doc(doc: &pdfcraft_engine::Document, current: usize) -> Result<Self, String> {
        if doc.info.pages.is_empty() {
            return Err(tr("没有可导出的页面").into());
        }
        Ok(Self {
            source: doc.export_source(),
            original: doc.bytes.clone(),
            password: doc.password.clone(),
            can_copy: doc.allows_copying(),
            can_assemble: doc.allows_assembly(),
            current: current.min(doc.info.pages.len() - 1),
        })
    }
    pub fn count(&self) -> usize {
        self.source.pages
    }
    pub fn current(&self) -> usize {
        self.current
    }

    fn check(&self, plan: &Plan) -> Result<(), String> {
        if plan.pages.is_empty()
            || plan.pages.len() > MAX_PAGES
            || plan.pages.iter().any(|&p| p >= self.count())
        {
            return Err(tr("页码范围无效，单次最多导出 10000 页").into());
        }
        if plan.mode == Mode::Pdfs {
            if !self.can_assemble {
                return Err(tr("此 PDF 不允许提取页面").into());
            }
        } else {
            if !self.can_copy {
                return Err(tr("此 PDF 不允许复制内容").into());
            }
            if !(36..=600).contains(&plan.dpi) || plan.gap > 128 {
                return Err(tr("图片参数无效").into());
            }
        }
        if plan.mode == Mode::Long {
            let (w, h) = self.dimensions(plan)?;
            let pixels = u64::from(w) * u64::from(h);
            let valid = match plan.format {
                ImageFormat::Png => pixels <= 512_000_000 && h <= 500_000,
                ImageFormat::Jpeg { .. } => pixels <= 48_000_000 && w <= 65_500 && h <= 65_500,
                _ => false,
            };
            if !valid {
                return Err(tr(TOO_LARGE).into());
            }
        }
        Ok(())
    }

    fn page_size(&self, page: usize, dpi: u32) -> Result<(u32, u32), String> {
        let &(w, h) = self
            .source
            .sizes
            .get(page)
            .ok_or_else(|| tr("没有可导出的页面").to_owned())?;
        let scale = effective_scale(w, h, dpi as f32 / 72.0);
        Ok((device_pixels(w, scale), device_pixels(h, scale)))
    }

    pub fn dimensions(&self, plan: &Plan) -> Result<(u32, u32), String> {
        let (mut width, mut height) = (0, 0u32);
        for (i, &page) in plan.pages.iter().enumerate() {
            let (w, h) = self.page_size(page, plan.dpi)?;
            width = width.max(w);
            height = height
                .checked_add(h)
                .and_then(|n| n.checked_add(if i > 0 { plan.gap } else { 0 }))
                .ok_or_else(|| tr(TOO_LARGE).to_owned())?;
        }
        Ok((width, height))
    }
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Parse one-based page ranges, accepting the punctuation used by Chinese keyboards.
/// Return unique zero-based indices in document order. Reject, never silently clamp.
pub fn page_range(input: &str, count: usize) -> Result<Vec<usize>, String> {
    let invalid = || tr("请输入有效页码，例如 1-3, 5").to_owned();
    if input.len() > 4096 {
        return Err(invalid());
    }
    let mut pages = BTreeSet::new();
    for part in input
        .replace(['，', '、', ';', '；'], ",")
        .replace(['–', '—', '－'], "-")
        .split(',')
    {
        let (a, b) = part.split_once('-').unwrap_or((part, part));
        let num = |s: &str| {
            s.trim()
                .parse::<usize>()
                .ok()
                .filter(|n| (1..=count).contains(n))
                .ok_or_else(invalid)
        };
        let (a, b) = (num(a)?, num(b)?);
        if a > b || b - a >= MAX_PAGES {
            return Err(invalid());
        }
        pages.extend((a - 1)..b);
        if pages.len() > MAX_PAGES {
            return Err(invalid());
        }
    }
    Ok(pages.into_iter().collect())
}

/// Image-only processing, done before encoding, on the same scanlines for
/// thumbnails, individual pages and the combined image.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
pub enum ColorMode {
    #[default]
    Color,
    Gray,
    BlackWhite,
}

impl ColorMode {
    fn apply(self, rgba: &mut [u8]) {
        for px in rgba.chunks_exact_mut(4) {
            // Renderer output is premultiplied. Composite once onto white paper.
            if px[3] != 255 {
                let white = 255 - px[3];
                for c in &mut px[..3] {
                    *c = c.saturating_add(white);
                }
                px[3] = 255;
            }
            if self != Self::Color {
                // Rec. 601 luma, rounded to the closest 8-bit value.
                let y =
                    ((77 * u32::from(px[0]) + 150 * u32::from(px[1]) + 29 * u32::from(px[2]) + 128)
                        >> 8) as u8;
                let output = if self == Self::Gray {
                    y
                } else if y >= 160 {
                    255
                } else {
                    0
                };
                px[..3].fill(output);
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub mode: Mode,
    pub format: ImageFormat,
    pub pages: Vec<usize>,
    pub dpi: u32,
    pub gap: u32,
    pub color: ColorMode,
}
impl Plan {
    pub fn extension(&self) -> &'static str {
        if self.mode == Mode::Pdfs {
            "pdf"
        } else {
            self.format.extension()
        }
    }
    fn targets(&self, dir: &Path, stem: &str, count: usize) -> Result<Vec<PathBuf>, String> {
        let ext = self.extension();
        if self.mode == Mode::Long {
            let suffix = dir.extension().and_then(|e| e.to_str()).unwrap_or_default();
            if !(suffix.eq_ignore_ascii_case(ext)
                || ext == "jpg" && suffix.eq_ignore_ascii_case("jpeg"))
            {
                return Err(tr("请使用 .{extension} 格式导出").replace("{extension}", ext));
            }
            return Ok(vec![dir.to_owned()]);
        }
        if !dir.is_dir()
            || stem.is_empty()
            || stem.contains(['/', '\\'])
            || matches!(stem, "." | "..")
        {
            return Err(tr("请选择有效的导出文件夹和文件名").into());
        }
        let digits = count.to_string().len().max(3);
        let mut seen = BTreeSet::new();
        self.pages
            .iter()
            .map(|&page| {
                let path = dir.join(format!("{stem}-{:0digits$}.{ext}", page + 1));
                if !seen.insert(page) || path.symlink_metadata().is_ok() {
                    return Err(tr("文件已存在，请修改前缀或更换文件夹").to_owned()
                        + "\n"
                        + &path.display().to_string());
                }
                Ok(path)
            })
            .collect()
    }
}

#[derive(Clone, Default)]
pub struct Progress {
    done: Arc<AtomicUsize>,
    cancelled: Arc<AtomicBool>,
}
impl Progress {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
    pub fn completed(&self) -> usize {
        self.done.load(Ordering::Relaxed)
    }
    fn check(&self) -> Result<(), String> {
        if self.cancelled.load(Ordering::Relaxed) {
            Err(tr(CANCELLED).into())
        } else {
            Ok(())
        }
    }
    fn next(&self) {
        self.done.fetch_add(1, Ordering::Relaxed);
    }
}

pub struct Staged {
    pub(crate) files: Vec<(PathBuf, tempfile::TempPath)>,
    pub(crate) overwrite: bool,
}

fn stage(
    target: &Path,
    write: impl FnOnce(&mut fs::File) -> Result<(), String>,
) -> Result<tempfile::TempPath, String> {
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = tempfile::Builder::new()
        .prefix(".weave-pages-")
        .tempfile_in(parent)
        .map_err(err)?;
    write(file.as_file_mut())?;
    file.as_file().sync_all().map_err(err)?;
    Ok(file.into_temp_path())
}

impl Snapshot {
    pub fn prepare(
        &self,
        plan: &Plan,
        destination: &Path,
        stem: &str,
        progress: &Progress,
    ) -> Result<Staged, String> {
        self.check(plan)?;
        progress.check()?;
        let targets = plan.targets(destination, stem, self.count())?;
        let mut files = Vec::with_capacity(targets.len());
        if plan.mode == Mode::Long {
            let file = stage(destination, |out| self.long_image(plan, out, progress))?;
            files.push((destination.to_owned(), file));
        } else {
            // Drop each raster and encoded page before starting the next page.
            let mut renderer = (plan.mode == Mode::Images)
                .then(|| PageRenderer::new(self.source.bytes.clone(), self.source.config.clone()));
            let mut session = Session::new();
            let id = if plan.mode == Mode::Pdfs {
                Some(
                    session
                        .open(
                            "pages.pdf",
                            None,
                            self.original.clone(),
                            self.password.as_deref(),
                        )
                        .map_err(err)?,
                )
            } else {
                None
            };
            for (path, &page) in targets.into_iter().zip(&plan.pages) {
                progress.check()?;
                let file =
                    stage(&path, |out| {
                        if let Some(id) = id {
                            let bytes = session.extract(id, &[page]).map_err(err)?;
                            out.write_all(bytes.as_ref()).map_err(err)
                        } else {
                            let (w, h) = self.source.sizes[page];
                            let scale = effective_scale(w, h, plan.dpi as f32 / 72.);
                            let r = renderer.as_mut().ok_or("没有可导出的页面")?.render(
                                RenderRequest {
                                    page,
                                    scale,
                                    ..Default::default()
                                },
                            );
                            if let Some(error) = r.error {
                                return Err(format!("{}: {error}", page + 1));
                            }
                            if (r.width, r.height) != self.page_size(page, plan.dpi)?
                                || r.width == 0
                                || r.rgba.len() != r.width as usize * r.height as usize * 4
                            {
                                return Err(tr("页面渲染尺寸不一致，请降低分辨率后重试").into());
                            }
                            progress.check()?;
                            let mut pixels = r.rgba;
                            plan.color.apply(pixels.bytes_mut());
                            let bytes = encode_image(
                                r.width,
                                r.height,
                                &pixels,
                                plan.format,
                                f64::from(scale) * 72.,
                            )?;
                            out.write_all(&bytes).map_err(err)
                        }
                    })?;
                files.push((path, file));
                progress.next();
            }
        }
        progress.check()?;
        Ok(Staged {
            files,
            overwrite: plan.mode == Mode::Long,
        })
    }

    fn long_image(
        &self,
        plan: &Plan,
        out: &mut fs::File,
        progress: &Progress,
    ) -> Result<(), String> {
        let (width, height) = self.dimensions(plan)?;
        match plan.format {
            ImageFormat::Png => {
                let mut encoder = png::Encoder::new(out, width, height);
                encoder.set_color(png::ColorType::Rgba);
                encoder.set_depth(png::BitDepth::Eight);
                encoder.set_compression(png::Compression::Fast);
                let ppm = (f64::from(plan.dpi) / 0.0254).round() as u32;
                encoder.set_pixel_dims(Some(png::PixelDimensions {
                    xppu: ppm,
                    yppu: ppm,
                    unit: png::Unit::Meter,
                }));
                let mut writer = encoder.write_header().map_err(err)?;
                let mut stream = writer.stream_writer().map_err(err)?;
                self.rows(plan, width, &mut stream, progress)?;
                stream.finish().map_err(err)?;
                writer.finish().map_err(err)
            }
            ImageFormat::Jpeg { quality } => {
                let mut pixels = Vec::new();
                pixels
                    .try_reserve_exact(width as usize * height as usize * 4)
                    .map_err(|_| tr(TOO_LARGE).to_owned())?;
                self.rows(plan, width, &mut pixels, progress)?;
                progress.check()?;
                let bytes = encode_jpeg(width, height, &pixels, quality, f64::from(plan.dpi))?;
                out.write_all(&bytes).map_err(err)
            }
            _ => Err(tr("此文件不支持所选导出格式").into()),
        }
    }

    fn rows(
        &self,
        plan: &Plan,
        width: u32,
        write: &mut impl Write,
        progress: &Progress,
    ) -> Result<(), String> {
        let mut renderer = PageRenderer::new(self.source.bytes.clone(), self.source.config.clone());
        let mut row = vec![255u8; width as usize * 4];
        for (i, &page) in plan.pages.iter().enumerate() {
            progress.check()?;
            let r = renderer.render(RenderRequest {
                page,
                scale: plan.dpi as f32 / 72.0,
                ..Default::default()
            });
            if let Some(error) = r.error {
                return Err(format!("{}: {error}", page + 1));
            }
            if (r.width, r.height) != self.page_size(page, plan.dpi)?
                || r.width > width
                || r.width == 0
                || r.rgba.len() != r.width as usize * r.height as usize * 4
            {
                return Err(tr("页面渲染尺寸不一致，请降低分辨率后重试").into());
            }
            row.fill(255);
            if i != 0 {
                for _ in 0..plan.gap {
                    write.write_all(&row).map_err(err)?;
                }
            }
            let left = (width - r.width) as usize / 2 * 4;
            for (n, scan) in r.rgba.chunks_exact(r.width as usize * 4).enumerate() {
                if n % 128 == 0 {
                    progress.check()?;
                }
                let slice = &mut row[left..left + scan.len()];
                slice.copy_from_slice(scan);
                plan.color.apply(slice);
                write.write_all(&row).map_err(err)?;
            }
            progress.next();
        }
        Ok(())
    }
}
