//! Pictures a document shows: `data:` URIs and files next to it. Web addresses are not
//! fetched (the editor works offline); they show as placeholders with their alt text.

use egui::{ColorImage, TextureHandle, Vec2, vec2};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Bound both dimensions before uploading a texture.
const MAX_TEXTURE: u32 = 2048;
const MAX_BYTES: u64 = 32 << 20;
const MAX_DECODED: u64 = 128 << 20;

enum Entry {
    Missing,
    Decoded {
        size: Vec2,
        image: Option<ColorImage>,
        texture: Option<TextureHandle>,
    },
}

#[derive(Default)]
pub struct Images {
    base: Option<PathBuf>,
    entries: HashMap<String, Entry>,
}

impl Images {
    /// Relative paths resolve against `base` (the document's folder).
    pub fn set_base(&mut self, base: Option<PathBuf>) {
        if self.base != base {
            self.base = base;
            self.entries.clear();
        }
    }

    fn load(&self, src: &str) -> Entry {
        let Some(bytes) = self.bytes(src) else {
            return Entry::Missing;
        };
        let Ok(mut reader) =
            image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()
        else {
            return Entry::Missing;
        };
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(MAX_DECODED);
        limits.max_image_width = Some(32768);
        limits.max_image_height = Some(32768);
        reader.limits(limits);
        let Ok(decoded) = reader.decode() else {
            return Entry::Missing;
        };
        let size = vec2(decoded.width() as f32, decoded.height() as f32);
        let decoded = if decoded.width().max(decoded.height()) > MAX_TEXTURE {
            decoded.resize(
                MAX_TEXTURE,
                MAX_TEXTURE,
                image::imageops::FilterType::Triangle,
            )
        } else {
            decoded
        };
        let rgba = decoded.to_rgba8();
        let image = ColorImage::from_rgba_unmultiplied(
            [rgba.width() as usize, rgba.height() as usize],
            rgba.as_raw(),
        );
        Entry::Decoded {
            size,
            image: Some(image),
            texture: None,
        }
    }

    /// The bytes a `src` names, if they are local.
    pub fn bytes(&self, src: &str) -> Option<Vec<u8>> {
        let src = src.trim();
        if src
            .get(..5)
            .is_some_and(|s| s.eq_ignore_ascii_case("data:"))
        {
            let rest = &src[5..];
            let comma = rest.find(',')?;
            let meta = &rest[..comma];
            let payload = &src[5 + comma + 1..];
            let bytes = if meta.to_ascii_lowercase().ends_with(";base64") {
                if payload.len() as u64 > MAX_BYTES * 4 / 3 + 4 {
                    return None;
                }
                base64_decode(payload)?
            } else {
                // A percent-escaped image contains arbitrary binary, not UTF-8.
                if payload.len() as u64 > MAX_BYTES * 3 {
                    return None;
                }
                percent_decode(payload)?
            };
            return (bytes.len() as u64 <= MAX_BYTES).then_some(bytes);
        }
        if src.starts_with("//") || src.contains("://") && !src.starts_with("file://") {
            return None;
        }
        let path = src.strip_prefix("file://").unwrap_or(src);
        let path = String::from_utf8(percent_decode(
            path.split(['?', '#']).next().unwrap_or(path),
        )?)
        .ok()?;
        let path = Path::new(&path);
        let path = match (&self.base, path.is_absolute()) {
            (Some(base), false) => base.join(path),
            _ => path.to_path_buf(),
        };
        use std::io::Read;
        let meta = std::fs::metadata(&path).ok()?;
        if !meta.is_file() || meta.len() > MAX_BYTES {
            return None;
        }
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .ok()?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        (bytes.len() as u64 <= MAX_BYTES).then_some(bytes)
    }

    /// Drop textures and cached data URLs that no longer appear in the document.
    pub(crate) fn retain_page(&mut self, page: &crate::layout::Page) {
        if self.entries.is_empty() {
            return;
        }
        let used: std::collections::HashSet<_> = page
            .items
            .iter()
            .filter_map(|item| match item {
                crate::layout::Item::Image { src, .. } => Some(src.as_str()),
                _ => None,
            })
            .collect();
        self.entries.retain(|src, _| used.contains(src.as_str()));
    }

    /// The texture for `src`, uploading it on first use.
    pub fn texture(&mut self, ctx: &egui::Context, src: &str) -> Option<&TextureHandle> {
        self.size(src)?;
        let Some(Entry::Decoded { image, texture, .. }) = self.entries.get_mut(src) else {
            return None;
        };
        if texture.is_none() {
            let image = image.take()?;
            *texture = Some(ctx.load_texture(
                format!("weave-rich-image-{src:.64}"),
                image,
                egui::TextureOptions::LINEAR,
            ));
        }
        texture.as_ref()
    }

    pub fn size(&mut self, src: &str) -> Option<Vec2> {
        if !self.entries.contains_key(src) {
            let entry = self.load(src);
            self.entries.insert(src.to_string(), entry);
        }
        match self.entries.get(src)? {
            Entry::Decoded { size, .. } => Some(*size),
            Entry::Missing => None,
        }
    }
}

impl crate::layout::ImageSizes for Images {
    fn image_size(&mut self, src: &str) -> Option<Vec2> {
        self.size(src)
    }
}

pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut buffer = 0u32;
    let mut bits = 0;
    for c in text.bytes() {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        } as u32;
        buffer = buffer << 6 | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn percent_decode(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len().min(MAX_BYTES as usize));
    let mut i = 0;
    while i < bytes.len() {
        if out.len() == MAX_BYTES as usize {
            return None;
        }
        if bytes[i] == b'%'
            && let Some(hex) = text.get(i + 1..i + 3)
            && let Ok(byte) = u8::from_str_radix(hex, 16)
        {
            out.push(byte);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64() {
        assert_eq!(base64_decode("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64_decode("aGVs\nbG8").unwrap(), b"hello");
        assert_eq!(base64_decode("a$"), None);
    }

    #[test]
    fn data_uris_and_files() {
        let images = Images::default();
        assert_eq!(images.bytes("data:text/plain,a%20b").unwrap(), b"a b");
        assert_eq!(images.bytes("data:image/png;base64,aGk=").unwrap(), b"hi");
        assert_eq!(
            images.bytes("data:image/png,%89PNG%0D%0A%1a%0a").unwrap(),
            b"\x89PNG\r\n\x1a\n"
        );
        assert_eq!(images.bytes("https://example.com/a.png"), None);
        let dir = tempfile_dir();
        std::fs::write(dir.join("图 1.png"), b"x").unwrap();
        let mut images = Images::default();
        images.set_base(Some(dir.clone()));
        assert_eq!(images.bytes("图%201.png").unwrap(), b"x");
        assert_eq!(images.bytes("./图 1.png?v=2").unwrap(), b"x");
        std::fs::File::create(dir.join("large.png"))
            .unwrap()
            .set_len(MAX_BYTES + 1)
            .unwrap();
        assert!(images.bytes("large.png").is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn tall_image_uses_a_bounded_texture_but_keeps_layout_size() {
        let mut png = Vec::new();
        image::RgbaImage::new(4, 4096)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let src = format!("data:image/png;base64,{}", encode(&png));
        let Entry::Decoded {
            size,
            image: Some(image),
            ..
        } = Images::default().load(&src)
        else {
            panic!("missing PNG");
        };
        assert_eq!(size, vec2(4.0, 4096.0));
        assert_eq!(image.size, [2, 2048]);
    }

    #[test]
    fn decodes_png_size() {
        let mut png = Vec::new();
        image::RgbaImage::new(3, 2)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let mut images = Images::default();
        let src = format!("data:image/png;base64,{}", encode(&png));
        assert_eq!(images.size(&src), Some(vec2(3.0, 2.0)));
        assert_eq!(images.size("missing.png"), None);
    }

    fn tempfile_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("weave-rich-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn encode(bytes: &[u8]) -> String {
        const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let n = (chunk[0] as u32) << 16
                | (*chunk.get(1).unwrap_or(&0) as u32) << 8
                | *chunk.get(2).unwrap_or(&0) as u32;
            out.push(T[(n >> 18) as usize & 63] as char);
            out.push(T[(n >> 12) as usize & 63] as char);
            out.push(if chunk.len() > 1 {
                T[(n >> 6) as usize & 63] as char
            } else {
                '='
            });
            out.push(if chunk.len() > 2 {
                T[n as usize & 63] as char
            } else {
                '='
            });
        }
        out
    }
}
