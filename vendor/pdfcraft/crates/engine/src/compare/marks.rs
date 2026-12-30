//! Keep visible review marks aligned with the editable content. Reuse a transparent
//! renderer for all marked pages in a layer. No changes are made to the source.

use crate::{Document, MarkKind, guard};
use pdfcraft_cos::{Document as Cos, ObjRef, Object, SaveOptions, write_incremental};
use pdfcraft_export::{Image, ImageLayer, Page};
use pdfcraft_render::{PageRenderer, RenderConfig, RenderRequest};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Default)]
pub(super) struct Layers {
    /// The original document minus the watermark streams rendered separately.
    pub body: Option<Cos>,
    below: BTreeMap<usize, Vec<Object>>,
    above: BTreeMap<usize, Vec<Object>>,
    annotations: BTreeMap<usize, Vec<usize>>,
}

impl Layers {
    pub(super) fn collect(doc: &Document, cos: &Cos, images: bool) -> Self {
        let mut layers = Self::default();
        if images {
            for a in &doc.info.annotations {
                // Never turn note text, hyperlinks, popups or review threads into page content.
                if !a.is_reply()
                    && (a.fill_sign
                        || matches!(
                            a.subtype.as_str(),
                            "Stamp"
                                | "Ink"
                                | "FreeText"
                                | "Highlight"
                                | "Underline"
                                | "StrikeOut"
                                | "Squiggly"
                                | "Square"
                                | "Circle"
                                | "Line"
                                | "Polygon"
                                | "PolyLine"
                        ))
                {
                    layers.annotations.entry(a.page).or_default().push(a.index);
                }
            }
        }
        if !doc.marks().contains(&MarkKind::Watermark) {
            return layers;
        }
        // Only split our own independent watermark streams. In particular a rotated
        // heading in an ordinary PDF remains editable. Stamps are always above the text.
        for (i, page) in pdfcraft_model::pages(cos).into_iter().enumerate() {
            let dict = cos.get(page.obj);
            let Some(contents) = dict.as_dict().and_then(|d| d.get(b"Contents")) else { continue };
            let resolved = cos.resolve(contents);
            let list = resolved.as_array().map_or(std::slice::from_ref(contents), |array| array.as_slice());
            let mut body = Vec::new();
            let mut below = Vec::new();
            let mut above = Vec::new();
            let mut behind = true;
            for item in list {
                let stream = cos.resolve(item);
                match stream.as_dict().and_then(|d| d.name(b"PCMark")) {
                    Some(b"Watermark") if behind => below.push(item.clone()),
                    Some(b"Watermark") => above.push(item.clone()),
                    kind => {
                        behind &= kind == Some(b"Background");
                        body.push(item.clone());
                    }
                }
            }
            if below.is_empty() && above.is_empty() {
                continue;
            }
            let copy = layers.body.get_or_insert_with(|| cos.clone());
            if copy.update_dict(page.obj, |d| d.set(b"Contents".to_vec(), Object::Array(body))).is_err() {
                continue;
            }
            if images && !below.is_empty() {
                layers.below.insert(i, below);
            }
            if images && !above.is_empty() {
                layers.above.insert(i, above);
            }
        }
        layers
    }

    pub(super) fn include(mut self, doc: &Document, cos: &Cos, pages: &mut [Page], budget: &mut usize, truncated: &mut Vec<usize>) {
        if self.annotations.is_empty() && self.above.is_empty() && self.below.is_empty() {
            return;
        }
        let refs = pdfcraft_annot::page_refs(cos).unwrap_or_default();
        for index in self.annotations.keys() {
            self.above.entry(*index).or_default();
        }
        for (layer, mut groups) in [(ImageLayer::Behind, self.below), (ImageLayer::Over, self.above)] {
            if groups.is_empty() {
                continue;
            }
            let renderer = guard(|| {
                let mut alone = if layer == ImageLayer::Over && !self.annotations.is_empty() {
                    pdfcraft_annot::with_missing_appearances(cos).unwrap_or_else(|| cos.clone())
                } else {
                    cos.clone()
                };
                groups.retain(|&index, streams| {
                    let Some(&page) = refs.get(index) else {
                        truncated.push(index);
                        return false;
                    };
                    let mut annotations = Vec::new();
                    if layer == ImageLayer::Over
                        && let Some(indices) = self.annotations.get_mut(&index)
                    {
                        annotations = visible_appearances(&alone, page, indices);
                    }
                    if annotations.is_empty() && streams.is_empty() {
                        return false;
                    }
                    // Write a direct array on this copy. A shared indirect /Annots must
                    // not alter the selection on any other page.
                    let updated = alone.update_dict(page, |d| {
                        d.set(b"Contents".to_vec(), Object::Array(std::mem::take(streams)));
                        d.set(b"Annots".to_vec(), Object::Array(annotations));
                    });
                    if updated.is_err() {
                        truncated.push(index);
                        return false;
                    }
                    true
                });
                if groups.is_empty() {
                    return None;
                }
                let bytes = write_incremental(&alone, &SaveOptions::default()).ok()?;
                let config = RenderConfig {
                    transparent: true,
                    hide_comments: false,
                    system_fonts: false,
                    reading_colors: Default::default(),
                    ..doc.config.clone()
                };
                Some(PageRenderer::new(Arc::new(bytes), config))
            })
            .ok()
            .flatten();
            let Some(mut renderer) = renderer else {
                truncated.extend(groups.keys());
                continue;
            };
            for index in groups.into_keys() {
                let Some(page) = pages.get_mut(index) else { continue };
                if *budget == 0 {
                    truncated.push(index);
                    continue;
                }
                match guard(|| appearance(&mut renderer, index, page, layer)) {
                    Ok(Ok(Some(image))) if image.bytes.len() <= *budget => {
                        *budget -= image.bytes.len();
                        if layer == ImageLayer::Behind {
                            page.images.insert(0, image);
                        } else {
                            page.images.push(image);
                        }
                    }
                    Ok(Ok(None)) => {} // transparent or clipped outside the CropBox
                    _ => truncated.push(index),
                }
            }
        }
        truncated.sort_unstable();
        truncated.dedup();
    }
}

fn visible_appearances(cos: &Cos, page: ObjRef, indices: &mut [usize]) -> Vec<Object> {
    let Some(entries) = cos.get(page).as_dict().and_then(|d| d.get(b"Annots")).map(|o| cos.resolve(o)) else { return Vec::new() };
    let Some(entries) = entries.as_array() else { return Vec::new() };
    indices.sort_unstable();
    indices
        .iter()
        .filter_map(|&i| {
            let entry = entries.get(i)?;
            let obj = cos.resolve(entry);
            let d = obj.as_dict()?;
            // Hidden and NoView. A hidden stamp must never become visible in another format.
            if d.get(b"F").and_then(|f| cos.resolve(f).as_int()).unwrap_or_default() & (2 | 32) != 0 {
                return None;
            }
            let ap = cos.resolve(d.get(b"AP")?);
            ap.as_dict()?.contains(b"N").then(|| entry.clone())
        })
        .collect()
}

fn appearance(renderer: &mut PageRenderer, index: usize, page: &Page, layer: ImageLayer) -> Result<Option<Image>, ()> {
    let scale = (2304. / page.width.max(page.height).max(1.)).min(2.5) as f32;
    let r = renderer.render(RenderRequest { page: index, scale, ..Default::default() });
    let (w, h) = (r.width as usize, r.height as usize);
    if r.error.is_some() || w == 0 || h == 0 || r.rgba.len() != w.checked_mul(h).and_then(|px| px.checked_mul(4)).ok_or(())? {
        return Err(());
    }
    // Transparent margins must not expand an inline image into an empty page in HTML.
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for (y, row) in r.rgba.chunks_exact(4 * w).enumerate() {
        let mut pixels = row.chunks_exact(4);
        let Some(first) = pixels.position(|px| px[3] != 0) else { continue };
        let last = pixels.rposition(|px| px[3] != 0).map_or(first, |n| first + 1 + n);
        x0 = x0.min(first);
        x1 = x1.max(last + 1);
        y0 = y0.min(y);
        y1 = y + 1;
    }
    if x0 >= x1 || y0 >= y1 {
        return Ok(None);
    }
    let mut rgba = Vec::with_capacity((x1 - x0) * (y1 - y0) * 4);
    for row in r.rgba.chunks_exact(w * 4).take(y1).skip(y0) {
        rgba.extend_from_slice(row.get(x0 * 4..x1 * 4).ok_or(())?);
    }
    let bytes = crate::export::encode_png((x1 - x0) as u32, (y1 - y0) as u32, &rgba).map_err(|_| ())?;
    let (dx, dy) = (page.width / w as f64, page.height / h as f64);
    Ok(Some(Image {
        ext: "png",
        bytes: Arc::from(bytes),
        layer,
        rect: [x0 as f64 * dx, (h - y1) as f64 * dy, x1 as f64 * dx, (h - y0) as f64 * dy],
        size: [(x1 - x0) as f64 * dx, (y1 - y0) as f64 * dy],
        rotation: 0.,
    }))
}
