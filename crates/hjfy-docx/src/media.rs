//! Media preparation pipeline for `hjfy-docx`.
//!
//! - PNG / JPEG images from `\includegraphics` are embedded natively into `word/media/`.
//! - PDF vector figures (`IMAGE_TYPE_PDF`) are rasterized in pure Rust via `hayro`
//!   (300 DPI default, zero external binaries) through the `PdfRasterizer` trait.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock};

use crate::ir::CapturedImage;

/// `pdftexdir/image.h` constants.
pub const IMAGE_TYPE_PDF: u8 = 1;
pub const IMAGE_TYPE_PNG: u8 = 2;
pub const IMAGE_TYPE_JPG: u8 = 3;

/// 1 TeX pt = 65536 sp; 1 pt = 12700 EMU.
const MAX_WIDTH_EMU_SINGLE_COL: i64 = 5_852_160; // 6.4 in full-page width
const MAX_WIDTH_EMU_TWO_COL: i64 = 2_880_000; // ~3.15 in column width in 2-col layout
const MAX_HEIGHT_EMU: i64 = 8_229_600; // 9.0 in max vertical height on A4/Letter page
const DEFAULT_WIDTH_EMU: i64 = 4_572_000; // 5.0 in fallback

/// Returns true if a TeX image's requested width exceeds a single column of a
/// two-column academic page (> 280pt ≈ 3.89 in), indicating a `figure*` / teaser.
pub fn is_full_width_image(img: &CapturedImage) -> bool {
    img.width_sp > 280 * 65_536
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaFormat {
    Png,
    Jpeg,
}

#[derive(Debug, Clone)]
pub struct PreparedMedia {
    pub format: MediaFormat,
    pub bytes: Vec<u8>,
    pub width_emu: i64,
    pub height_emu: i64,
}

/// Extensible trait for PDF-to-PNG rasterization (defaults to pure-Rust `HayroRasterizer`).
pub trait PdfRasterizer {
    fn rasterize_page(&self, pdf_bytes: Vec<u8>, page_1based: usize, dpi: f32) -> Option<(Vec<u8>, u32, u32)>;
}

/// Pure-Rust PDF rasterizer backed by `hayro`.
pub struct HayroRasterizer;

impl PdfRasterizer for HayroRasterizer {
    fn rasterize_page(&self, pdf_bytes: Vec<u8>, page_1based: usize, dpi: f32) -> Option<(Vec<u8>, u32, u32)> {
        let data = Arc::new(pdf_bytes);
        let pdf = hayro::hayro_syntax::Pdf::new(data).ok()?;
        let page_idx = page_1based.saturating_sub(1);
        let pages = pdf.pages();
        let page = pages.get(page_idx)?;

        let scale = (dpi / 72.0).clamp(1.0, 4.5);
        let cache = hayro::RenderCache::new();
        let interpreter_settings = hayro::hayro_interpret::InterpreterSettings::default();
        let render_settings = hayro::RenderSettings::default();
        let pixmap_settings = hayro::PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: hayro::vello_cpu::color::palette::css::WHITE,
        };

        let pixmap = hayro::render(
            page,
            &cache,
            &interpreter_settings,
            &render_settings,
            &pixmap_settings,
        );
        let width = pixmap.width() as u32;
        let height = pixmap.height() as u32;
        if width == 0 || height == 0 {
            return None;
        }
        let png_bytes = pixmap.into_png().ok()?;
        Some((png_bytes, width, height))
    }
}

/// Resolves an image path captured from `pdfTeX`, falling back to `kpsewhich`
/// for TeX Live system graphics (e.g. `twemojis`'s `all-twemojis.pdf`).
fn resolve_media_path(raw: &str) -> Option<PathBuf> {
    let direct = Path::new(raw);
    if direct.is_file() {
        return Some(direct.to_path_buf());
    }
    static KPSE_CACHE: OnceLock<Mutex<HashMap<String, Option<PathBuf>>>> = OnceLock::new();
    let cache = KPSE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(hit) = guard.get(raw)
    {
        return hit.clone();
    }
    let resolved = Command::new("kpsewhich")
        .arg(raw)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| {
            let s = String::from_utf8_lossy(&o.stdout).trim().to_owned();
            let p = PathBuf::from(s);
            p.is_file().then_some(p)
        });
    if let Ok(mut guard) = cache.lock() {
        guard.insert(raw.to_owned(), resolved.clone());
    }
    resolved
}

/// Loads (or rasterizes via `hayro`) an image captured from `pdfTeX` and computes
/// its display bounding box in OOXML EMUs.
pub fn prepare_media(
    img: &CapturedImage,
    enable_pdf_raster: bool,
    two_column: bool,
) -> Option<PreparedMedia> {
    let resolved = resolve_media_path(&img.path)?;
    let path = resolved.as_path();
    let raw = fs::read(path).ok()?;

    let (format, bytes, px_w, px_h) = match detect_format(img.img_type, &raw, path) {
        Some(DetectedKind::Png) => {
            let (w, h) = parse_png_dimensions(&raw).unwrap_or((800, 600));
            (MediaFormat::Png, raw, w, h)
        }
        Some(DetectedKind::Jpeg) => {
            let (w, h) = parse_jpeg_dimensions(&raw).unwrap_or((800, 600));
            (MediaFormat::Jpeg, raw, w, h)
        }
        Some(DetectedKind::Pdf) => {
            if !enable_pdf_raster {
                return None;
            }
            let rasterizer = HayroRasterizer;
            let (png_bytes, w, h) = rasterizer.rasterize_page(raw, img.page_num.max(1) as usize, 240.0)?;
            (MediaFormat::Png, png_bytes, w, h)
        }
        None => return None,
    };

    let max_w = if two_column {
        MAX_WIDTH_EMU_TWO_COL
    } else {
        MAX_WIDTH_EMU_SINGLE_COL
    };
    let (width_emu, height_emu) = compute_emu_extent(img.width_sp, img.height_sp, px_w, px_h, max_w);
    Some(PreparedMedia {
        format,
        bytes,
        width_emu,
        height_emu,
    })
}

#[derive(Debug, Clone, Copy)]
enum DetectedKind {
    Png,
    Jpeg,
    Pdf,
}

fn detect_format(img_type: u8, bytes: &[u8], path: &Path) -> Option<DetectedKind> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(DetectedKind::Png);
    }
    if bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        return Some(DetectedKind::Jpeg);
    }
    if bytes.starts_with(b"%PDF-") {
        return Some(DetectedKind::Pdf);
    }
    match img_type {
        IMAGE_TYPE_PNG => Some(DetectedKind::Png),
        IMAGE_TYPE_JPG => Some(DetectedKind::Jpeg),
        IMAGE_TYPE_PDF => Some(DetectedKind::Pdf),
        _ => match path.extension().and_then(|e| e.to_str()).map(|s| s.to_ascii_lowercase()).as_deref() {
            Some("png") => Some(DetectedKind::Png),
            Some("jpg" | "jpeg") => Some(DetectedKind::Jpeg),
            Some("pdf") => Some(DetectedKind::Pdf),
            _ => None,
        },
    }
}

fn compute_emu_extent(
    width_sp: i32,
    height_sp: i32,
    px_w: u32,
    px_h: u32,
    max_width_emu: i64,
) -> (i64, i64) {
    let mut cx = if width_sp > 0 {
        ((width_sp as i64) * 12_700) / 65_536
    } else {
        (px_w as i64) * 9_525 // 96 DPI fallback
    };
    let mut cy = if height_sp > 0 {
        ((height_sp as i64) * 12_700) / 65_536
    } else if px_w > 0 && px_h > 0 {
        (cx * (px_h as i64)) / (px_w as i64)
    } else {
        (cx * 3) / 4
    };

    if cx <= 0 {
        cx = DEFAULT_WIDTH_EMU.min(max_width_emu);
    }
    if cy <= 0 {
        cy = (cx * (px_h.max(1) as i64)) / (px_w.max(1) as i64);
    }

    // Repair aspect-ratio distortion when TeX's \Gscale@box / \rlap wrapper reports a
    // scaled width alongside an unscaled natural PDF height (e.g. 219pt x 555pt for a
    // 1600x1120 landscape figure). If (cx/cy) deviates >15% from actual pixel ratio,
    // recompute height from cx and true pixel dimensions.
    if px_w > 0 && px_h > 0 && cx > 0 && cy > 0 {
        let expected_cy = (cx * (px_h as i64)) / (px_w as i64);
        if expected_cy > 0
            && (cy.saturating_mul(100) > expected_cy.saturating_mul(115)
                || cy.saturating_mul(115) < expected_cy.saturating_mul(100))
        {
            cy = expected_cy;
        }
    }

    if cx > max_width_emu {
        cy = (cy * max_width_emu) / cx;
        cx = max_width_emu;
    }
    if cy > MAX_HEIGHT_EMU {
        cx = (cx * MAX_HEIGHT_EMU) / cy;
        cy = MAX_HEIGHT_EMU;
    }
    (cx.max(91_440), cy.max(91_440))
}

fn parse_png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    if w > 0 && h > 0 { Some((w, h)) } else { None }
}

fn parse_jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let mut i = 2usize;
    while i + 9 < bytes.len() {
        if bytes[i] != 0xFF {
            i += 1;
            continue;
        }
        while i < bytes.len() && bytes[i] == 0xFF {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let marker = bytes[i];
        i += 1;
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        if i + 2 > bytes.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
        if seg_len < 2 || i + seg_len > bytes.len() {
            break;
        }
        // SOF0..SOF3, SOF5..SOF7, SOF9..SOF11, SOF13..SOF15
        let is_sof = matches!(
            marker,
            0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF
        );
        if is_sof && seg_len >= 7 {
            let h = u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]) as u32;
            let w = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
            if w > 0 && h > 0 {
                return Some((w, h));
            }
        }
        i += seg_len;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repairs_distorted_tex_aspect_ratio_from_pixel_dims() {
        // Simulates w10_01 Fig 1: width_sp=219pt, height_sp=555pt, actual PNG 1600x1120
        let (cx, cy) = compute_emu_extent(
            219 * 65_536,
            555 * 65_536,
            1600,
            1120,
            MAX_WIDTH_EMU_TWO_COL,
        );
        assert_eq!(cx, 219 * 12_700);
        let expected_cy = (cx * 1120) / 1600;
        assert!((cy - expected_cy).abs() <= 2, "cx={cx} cy={cy} expected={expected_cy}");
    }
}
