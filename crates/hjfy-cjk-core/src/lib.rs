//! Core CJK engine for `hjfy-pdflatex`.
//!
//! Provides selective CJK UTF-8 decoding, NFSS-driven OpenType/TrueType font
//! selection and metrics, kinsoku line-breaking and CJK-Latin glue rules,
//! PDF CID Type0 font subsetting (`CFF` and `TrueType`) with `/ToUnicode`
//! CMaps, and UTF-16BE PDF bookmark/metadata encoding.

pub mod fonts;
pub mod kinsoku;
pub mod pdf_embed;
pub mod prose_dump;
pub mod prose_trace;
pub mod unicode;

use std::sync::Mutex;

pub use fonts::{CjkFamily, CjkFontConfig, CjkLang, CjkStyle, FontError, FontStore, ShapedChar};
pub use kinsoku::{BreakGlue, cjk_latin_glue, inter_cjk_glue};
pub use pdf_embed::{ExportedPdfFont, UsedGlyphRegistry, encode_pdf_string_utf16be};
pub use unicode::{CjkCharClass, classify_cjk, decode_cjk_utf8, is_cjk_intercepted};

/// Main stateful CJK engine instance for a single `hjfy-pdflatex` compilation run.
pub struct CjkEngine {
    pub fonts: FontStore,
    pub usage: Mutex<UsedGlyphRegistry>,
}

impl CjkEngine {
    pub fn new(config: CjkFontConfig) -> Result<Self, FontError> {
        let fonts = FontStore::load(config)?;
        Ok(Self {
            fonts,
            usage: Mutex::new(UsedGlyphRegistry::default()),
        })
    }

    pub fn from_env_and_system() -> Result<Self, FontError> {
        let config = CjkFontConfig::from_env_and_defaults();
        Self::new(config)
    }

    pub fn reset_usage(&self) {
        if let Ok(mut guard) = self.usage.lock() {
            guard.clear();
        }
    }

    pub fn shape_char(
        &self,
        cp: u32,
        font_size_sp: i32,
        nfss_family: &str,
        nfss_series: &str,
        nfss_shape: &str,
        tex_font_name: &str,
    ) -> ShapedChar {
        let style = fonts::classify_nfss(nfss_family, nfss_series, nfss_shape, tex_font_name);
        self.fonts.shape_char(cp, font_size_sp, style)
    }

    pub fn mark_glyph_used(&self, face_id: u16, glyph_id: u16, cp: u32) -> u16 {
        self.usage
            .lock()
            .map(|mut guard| guard.mark_used(face_id, glyph_id, cp))
            .unwrap_or(0)
    }

    pub fn used_face_ids(&self) -> Vec<u16> {
        self.usage
            .lock()
            .map(|g| g.used_face_ids())
            .unwrap_or_default()
    }

    pub fn export_pdf_font(&self, face_id: u16) -> Result<ExportedPdfFont, FontError> {
        let snap = self
            .usage
            .lock()
            .ok()
            .and_then(|g| g.face_usage_snapshot(face_id))
            .ok_or(FontError::UnknownFace(face_id))?;
        let face_entry = self
            .fonts
            .face(face_id)
            .ok_or(FontError::UnknownFace(face_id))?;
        pdf_embed::export_pdf_font_with_remapper(
            face_id,
            face_entry,
            &snap.remapper,
            &snap.new_to_orig,
            &snap.new_to_unicode,
        )
    }
}
