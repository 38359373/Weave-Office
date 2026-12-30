//! Cached previews for the creation dialog, the saved palette and the cursor.
use pdfcraft_engine::{Session, SignatureImage, export::Exporter};
use std::{collections::VecDeque, sync::Arc};

#[derive(Clone)]
pub(crate) struct Preview {
    pub texture: egui::TextureHandle,
    pub points: [f32; 2],
}

impl Preview {
    pub fn draw(&self, ui: &egui::Ui, bounds: egui::Rect) {
        let [w, h] = self.points;
        let size = egui::vec2(w, h) * (bounds.width() / w).min(bounds.height() / h);
        ui.painter_at(bounds).image(
            self.texture.id(),
            egui::Rect::from_center_size(bounds.center(), size),
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
            egui::Color32::WHITE,
        );
    }

    pub fn size(&self, width_mm: u16) -> [f32; 2] {
        let [w, h] = self.points;
        let k = if width_mm > 0 { f32::from(width_mm.min(150)) * 72.0 / 25.4 / w } else { (200. / w.max(h)).min(1.0) };
        [w * k, h * k]
    }
}

struct Cached {
    data: Arc<Vec<u8>>,
    page: usize,
    preview: Result<Preview, String>,
}
#[derive(Default)]
pub(crate) struct Cache(VecDeque<Cached>);

impl Cache {
    pub fn clear(&mut self) {
        self.0.clear();
    }
    pub fn get(&mut self, ctx: &egui::Context, file: &str, data: &Arc<Vec<u8>>, page: usize) -> Result<Preview, String> {
        if let Some(item) = self.0.iter().find(|item| item.page == page && Arc::ptr_eq(&item.data, data)) {
            return item.preview.clone();
        }
        let preview = pdfcraft_engine::guard(|| pixels(file, data, page))
            .map_err(|e| e.to_string())
            .and_then(|r| r)
            .map(|(image, points)| Preview { texture: ctx.load_texture("stamp-preview", image, egui::TextureOptions::LINEAR), points });
        while self.0.len() >= 16 {
            self.0.pop_front();
        }
        self.0.push_back(Cached { data: data.clone(), page, preview: preview.clone() });
        preview
    }
}

fn pixels(file: &str, data: &Arc<Vec<u8>>, page: usize) -> Result<(egui::ColorImage, [f32; 2]), String> {
    let (source, points) = if let Ok(image) = SignatureImage::from_bytes(data) {
        let size = image.size();
        (image, [size[0] as f32, size[1] as f32])
    } else {
        // PDF stamps stay vector in the saved document. Only the on-screen thumbnail is rasterized.
        let mut session = Session::new();
        let bytes = if data.starts_with(b"%PDF") {
            data.clone()
        } else {
            session.create_from_images(&[(file.into(), data.as_ref().clone())]).map_err(|e| e.to_string())?
        };
        let id = session.open(file, None, bytes, None).map_err(|e| e.to_string())?;
        let doc = session.get(id).ok_or(tl!("Could not open this file"))?;
        if !doc.allows_copying() {
            return Err(tl!("This file does not allow copying").into());
        }
        let info = doc.info.pages.get(page).ok_or(tl!("Page not found"))?;
        let (w, h) = (info.width, info.height);
        if !(w.is_finite() && h.is_finite() && w.min(h) > 0. && w.max(h) <= 6000.) {
            return Err(tl!("This page is too large to use as a stamp").into());
        }
        let png = Exporter::new(doc).png(page, 72. * 512. / f64::from(w.max(h)))?;
        (SignatureImage::from_bytes(&png).map_err(|e| e.to_string())?, [w, h])
    };
    let [w, h] = source.size();
    let scale = (512. / (w.max(h) as f32)).min(1.);
    let (tw, th) = (((w as f32 * scale).round() as usize).max(1), ((h as f32 * scale).round() as usize).max(1));
    let mut rgba = Vec::with_capacity(tw * th * 4);
    for y in 0..th {
        for x in 0..tw {
            let at = (y * h / th * w + x * w / tw) * 4;
            rgba.extend_from_slice(&source.rgba()[at..at + 4]);
        }
    }
    Ok((egui::ColorImage::from_rgba_unmultiplied([tw, th], &rgba), points))
}
