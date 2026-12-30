//! Render a single live watermark on a private copy. Coalesce slider and typing
//! changes and only accept the newest result, including after a page switch.
use eframe::egui;
use pdfcraft_engine::{Document, Edit, Session, Watermark};
use pdfcraft_render::{PageRenderer, RenderRequest};
use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

#[derive(PartialEq, Clone)]
pub(super) struct Key {
    generation: u64,
    page: usize,
    watermark: Option<Watermark>,
    file: Option<(Arc<Vec<u8>>, usize)>,
    replace: bool,
}
impl Key {
    pub fn new(doc: &Document, page: usize, edit: &Option<Edit>) -> Self {
        let mut key = Key {
            generation: doc.edit_generation(),
            page,
            watermark: None,
            file: None,
            replace: false,
        };
        if let Some(Edit::AddWatermark {
            settings,
            file,
            replace,
            ..
        }) = edit
        {
            key.watermark = Some(settings.clone());
            key.file = file.as_ref().map(|f| (f.bytes.clone(), f.page));
            key.replace = *replace;
        }
        key
    }
}

fn render(
    bytes: Arc<Vec<u8>>,
    password: Option<String>,
    page: usize,
    edit: Option<Edit>,
) -> Result<egui::ColorImage, String> {
    let mut session = Session::new();
    let id = session
        .open("preview.pdf", None, bytes, password.as_deref())
        .map_err(|e| e.to_string())?;
    if let Some(edit) = edit {
        session.apply(id, edit).map_err(|e| e.to_string())?;
    }
    let src = session.get(id).ok_or("PDF")?.export_source();
    let &(w, h) = src.sizes.get(page).ok_or("PDF")?;
    let scale = 720.0 / w.max(h).max(1.);
    let r = PageRenderer::new(src.bytes, src.config).render(RenderRequest {
        page,
        scale,
        ..Default::default()
    });
    if let Some(error) = r.error {
        return Err(error);
    }
    let size = [r.width as usize, r.height as usize];
    if size.contains(&0) || size[0].saturating_mul(size[1]).saturating_mul(4) != r.rgba.len() {
        return Err("PDF".into());
    }
    Ok(egui::ColorImage::from_rgba_premultiplied(size, &r.rgba))
}

struct Job {
    key: Key,
    rx: mpsc::Receiver<Result<egui::ColorImage, String>>,
}
#[derive(Default)]
pub(super) struct Preview {
    wanted: Option<(Key, Instant)>,
    job: Option<Job>,
    bound: Option<Key>,
    pub texture: Option<egui::TextureHandle>,
    pub error: Option<String>,
}

impl Preview {
    pub fn refresh(
        &mut self,
        ctx: &egui::Context,
        doc: &Document,
        page: usize,
        edit: Option<Edit>,
    ) -> bool {
        let key = Key::new(doc, page, &edit);
        if self.wanted.as_ref().is_none_or(|(last, _)| *last != key) {
            self.wanted = Some((key.clone(), Instant::now()));
            // A failed preview never owns a texture. Retrying the same choice
            // after a quick switch must not reuse a stale success.
            if self.error.take().is_some() {
                self.bound = None;
            }
            if self
                .bound
                .as_ref()
                .is_some_and(|old| old.page != page || old.generation != key.generation)
            {
                self.texture = None;
                self.bound = None;
            }
        }
        if let Some(job) = self.job.take() {
            match job.rx.try_recv() {
                Ok(result) if job.key == key => {
                    self.bound = Some(key.clone());
                    match result {
                        Ok(image) => {
                            self.error = None;
                            self.texture = Some(ctx.load_texture(
                                "watermark-preview",
                                image,
                                egui::TextureOptions::LINEAR,
                            ));
                        }
                        Err(e) => {
                            self.texture = None;
                            self.error = Some(e);
                        }
                    }
                }
                Ok(_) => {}
                Err(mpsc::TryRecvError::Disconnected) if job.key == key => {
                    self.texture = None;
                    self.error = Some(crate::language::tr("预览不可用").to_owned());
                    self.bound = Some(key.clone());
                }
                Err(mpsc::TryRecvError::Disconnected) => {}
                Err(mpsc::TryRecvError::Empty) => self.job = Some(job),
            }
        }
        if self.bound.as_ref() == Some(&key) {
            return true;
        }
        if self.job.is_none()
            && self
                .wanted
                .as_ref()
                .is_some_and(|(_, time)| time.elapsed() >= Duration::from_millis(125))
        {
            let bytes = doc.bytes.clone();
            let password = doc.password.clone();
            let (tx, rx) = mpsc::channel();
            let wake = ctx.clone();
            let job = std::thread::Builder::new()
                .name("watermark-preview".into())
                .spawn(move || {
                    let result = pdfcraft_engine::guard(|| render(bytes, password, page, edit))
                        .map_err(|e| e.to_string())
                        .and_then(|r| r);
                    let _ = tx.send(result);
                    wake.request_repaint();
                });
            match job {
                Ok(_) => self.job = Some(Job { key, rx }),
                Err(e) => {
                    self.texture = None;
                    self.bound = Some(key);
                    self.error = Some(e.to_string());
                }
            }
        }
        ctx.request_repaint_after(Duration::from_millis(50));
        false
    }
}
