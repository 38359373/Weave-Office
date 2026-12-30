//! CJK watermarks use the text editor's bounded Type 3 writer and ToUnicode mapping.
//! Each used glyph gets one outline shared by every selected page.
use std::collections::{HashMap, HashSet};

use pdfcraft_cos::{Dict, Document, Object};
use pdfcraft_fonts::{CraftFont, first_non_win_ansi, japanese_glyph_from, literal, ui_cjk_fonts};

use super::fallback::{MAX_TYPE3_GLYPHS, Type3Glyph, type3_encode, type3_glyph, write_type3_glyphs};
use crate::{EditError, marks::n, place::page_fonts};

pub(crate) fn face(text: &str) -> Result<Option<&'static CraftFont>, char> {
    let Some(first) = text.lines().find_map(first_non_win_ansi) else { return Ok(None) };
    // Only simple, left-to-right scripts here. Don't draw a combining or contextual
    // script with one independently positioned glyph per character.
    let mut seen = HashSet::new();
    let mut faces = ui_cjk_fonts(!text.chars().any(|c| matches!(c, 'ぁ'..='ヿ')));
    for c in text.lines().flat_map(str::chars).filter(|&c| c != '\t' && seen.insert(c)) {
        if !pdfcraft_fonts::win_ansi_encodable(c)
            && !matches!(u32::from(c), 0x2e80..=0x30ff | 0x3100..=0x312f | 0x3400..=0x9fff | 0xf900..=0xfaff | 0xff01..=0xffef | 0x20000..=0x323af)
        {
            return Err(c);
        }
        faces.retain(|font| japanese_glyph_from(font, c).is_ok());
        if faces.is_empty() {
            return Err(c);
        }
    }
    faces.first().copied().map(Some).ok_or(first)
}

struct Row {
    width: f64,
    runs: Vec<(String, Vec<u8>)>,
}

pub(crate) struct WatermarkText {
    pub fonts: Dict,
    rows: Vec<Row>,
    pub widest: f64,
}

impl WatermarkText {
    pub fn new(doc: &mut Document, text: &str, pages: &[usize], all: &[pdfcraft_model::Page]) -> Result<Option<Self>, EditError> {
        let Some(face) = face(text).map_err(crate::place::undrawable)? else { return Ok(None) };
        let text = text.replace('\t', " ");
        let mut widths = HashMap::new();
        let mut glyphs = Vec::new();
        for ch in text.lines().flat_map(str::chars) {
            if widths.contains_key(&ch) {
                continue;
            }
            let (path, width) = type3_glyph(face, ch)?.ok_or_else(|| crate::place::undrawable(ch))?;
            let code = u8::try_from(glyphs.len() % MAX_TYPE3_GLYPHS + 1).map_err(|_| crate::place::undrawable(ch))?;
            widths.insert(ch, width);
            glyphs.push(Type3Glyph { code, ch, path, width });
        }
        // Reserve names used on ANY target page, including inherited resources.
        let mut names = Dict::new();
        for &i in pages {
            for (name, _) in page_fonts(doc, &all[i]).iter() {
                names.set(name.clone(), Object::Null);
            }
        }
        let subset = write_type3_glyphs(doc, &mut names, face, false, glyphs, MAX_TYPE3_GLYPHS);
        let mut fonts = Dict::new();
        for name in &subset.names {
            if let Some(font) = names.remove(name.as_bytes()) {
                fonts.set(name.as_bytes().to_vec(), Object::Ref(doc.add(font)));
            }
        }
        let mut rows = Vec::new();
        let mut widest = 0.0f64;
        for line in text.lines() {
            let width: f64 = line.chars().filter_map(|c| widths.get(&c)).sum();
            widest = widest.max(width);
            let runs = type3_encode(&subset, line).ok_or_else(|| EditError::Invalid("missing watermark glyph".into()))?;
            rows.push(Row { width, runs });
        }
        Ok(Some(Self { fonts, rows, widest }))
    }

    pub fn draw(&self, content: &mut Vec<u8>, size: f64) {
        let mut y = size * (0.575 * self.rows.len().saturating_sub(1) as f64 - 0.35);
        for row in &self.rows {
            content.extend(format!("1 0 0 1 {} {} Tm\n", n(-row.width * size / 2.0), n(y)).bytes());
            for (name, codes) in &row.runs {
                content.extend(format!("/{name} {} Tf ", n(size)).bytes());
                content.extend(literal(codes));
                content.extend_from_slice(b" Tj\n");
            }
            y -= size * 1.15;
        }
    }
}
