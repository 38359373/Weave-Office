//! A local review stamp. Its transparent PNG is what both the preview and the
//! PDF appearance use. Only the approved build fonts supply glyphs.
use std::sync::Arc;
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Design {
    pub round: bool,
    pub width: u16,
    pub height: u16,
    pub ink: [u8; 3],
    pub lines: [String; 3],
    pub font_size: u16,
}

impl Default for Design {
    fn default() -> Self {
        Self { round: false, width: 42, height: 22, ink: [188, 42, 48], font_size: 20, lines: [String::new(), tl!("Reviewed").into(), String::new()] }
    }
}

impl Design {
    pub fn render(&self) -> Result<Arc<Vec<u8>>, String> {
        if self.lines.iter().all(|l| l.trim().is_empty()) {
            return Err(tl!("Enter the stamp text").into());
        }
        let width = u32::from(self.width.clamp(12, 100)) * 12;
        let height = if self.round { width } else { u32::from(self.height.clamp(10, 70)) * 12 };
        let invalid = || tl!("Could not draw this stamp").to_owned();
        let mut pixels = Pixmap::new(width, height).ok_or_else(invalid)?;
        let (w, h) = (width as f32, height as f32);
        let mut paint = Paint::default();
        paint.set_color_rgba8(self.ink[0], self.ink[1], self.ink[2], 255);
        let stroke = Stroke { width: (w.min(h) * 0.024).clamp(4.0, 12.0), ..Default::default() };
        let inset = stroke.width * 1.15;
        let border = if self.round {
            PathBuilder::from_circle(w / 2.0, h / 2.0, w / 2.0 - inset).ok_or_else(invalid)?
        } else {
            PathBuilder::from_rect(Rect::from_xywh(inset, inset, w - 2.0 * inset, h - 2.0 * inset).ok_or_else(invalid)?)
        };
        pixels.stroke_path(&border, &paint, &stroke, Transform::identity(), None);
        let lines: Vec<_> = self.lines.iter().enumerate().filter(|(_, l)| !l.trim().is_empty()).collect();
        let n = lines.len() as f32;
        let line_height = h * if self.round { 0.63 } else { 0.78 } / n;
        let fonts = pdfcraft_fonts::ui_cjk_fonts(true).into_iter().chain(pdfcraft_fonts::document_latin_fonts(false)).collect::<Vec<_>>();
        for (row, (index, text)) in lines.into_iter().enumerate() {
            let mut glyphs = Vec::new();
            let mut advance = 0.0;
            for c in text.trim().chars().take(40) {
                let glyph = fonts
                    .iter()
                    .find_map(|font| pdfcraft_fonts::japanese_glyph_from(font, c).ok())
                    .ok_or_else(|| crate::content_ui::undrawable_message(c))?;
                advance += glyph.width as f32;
                glyphs.push(glyph);
            }
            let centre = h / 2.0 + (row as f32 + 0.5 - n / 2.0) * line_height;
            let fit_width = w * if self.round && (centre - h / 2.0).abs() > 1.0 {
                0.67
            } else if self.round {
                0.81
            } else {
                0.86
            };
            let requested = f32::from(self.font_size) * (12.0 * 25.4 / 72.0) * if index == 1 { 1.0 } else { 0.69 };
            let em = requested.min(line_height * 0.9).min(fit_width / advance.max(0.01));
            let mut x = (w - advance * em) / 2.0;
            let mut path = PathBuilder::new();
            for glyph in glyphs {
                for contour in glyph.contours {
                    for (i, p) in contour.into_iter().enumerate() {
                        let x = x + p[0] as f32 * em;
                        let y = centre + (0.37 - p[1] as f32) * em;
                        if i == 0 {
                            path.move_to(x, y);
                        } else {
                            path.line_to(x, y);
                        }
                    }
                    path.close();
                }
                x += glyph.width as f32 * em;
            }
            pixels.fill_path(&path.finish().ok_or_else(invalid)?, &paint, FillRule::Winding, Transform::identity(), None);
        }
        pixels.encode_png().map(Arc::new).map_err(|e| e.to_string())
    }
}
