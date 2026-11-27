//! PDF CID Type0 font subsetting (`CFF` and `TrueType`), `/W` width arrays,
//! `/ToUnicode` CMap generation, and UTF-16BE PDF bookmark/metadata encoding.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use subsetter::GlyphRemapper;
use ttf_parser::{RawFace, Tag};

use crate::fonts::{FontError, LoadedFace};

/// Per-face sequential glyph remapper and Unicode map.
///
/// Assigns sequential subset GIDs (`1, 2, 3, ...`) on first use in the exact
/// same order `subsetter::GlyphRemapper` assigns them, so page streams can emit
/// `<new_gid:04X> Tj` immediately during `pdf_hlist_out` and `finish_pdf_file`
/// embeds a compact subsetted font matching those exact CIDs.
#[derive(Debug)]
struct FaceUsage {
    remapper: GlyphRemapper,
    /// `new_gid -> orig_gid`
    new_to_orig: BTreeMap<u16, u16>,
    /// `new_gid -> primary_unicode_scalar`
    new_to_unicode: BTreeMap<u16, u32>,
}

impl Default for FaceUsage {
    fn default() -> Self {
        let mut remapper = GlyphRemapper::new();
        remapper.remap(0); // always reserve .notdef at GID 0
        let mut new_to_orig = BTreeMap::new();
        new_to_orig.insert(0, 0);
        Self {
            remapper,
            new_to_orig,
            new_to_unicode: BTreeMap::new(),
        }
    }
}

/// Tracks which `(face_id, orig_gid)` pairs and Unicode codepoints were emitted
/// during a compilation run, returning compact sequential subset GIDs.
#[derive(Debug, Default)]
pub struct UsedGlyphRegistry {
    by_face: BTreeMap<u16, FaceUsage>,
}

pub(crate) struct FaceUsageSnapshot {
    pub remapper: GlyphRemapper,
    pub new_to_orig: BTreeMap<u16, u16>,
    pub new_to_unicode: BTreeMap<u16, u32>,
}

impl UsedGlyphRegistry {
    pub fn clear(&mut self) {
        self.by_face.clear();
    }

    /// Marks `(face_id, orig_gid)` used for `cp` and returns the compact subset
    /// GID (`0` for `.notdef`, `1..N` for real glyphs) to emit in `<GGGG> Tj`.
    pub fn mark_used(&mut self, face_id: u16, orig_gid: u16, cp: u32) -> u16 {
        let usage = self.by_face.entry(face_id).or_default();
        if orig_gid == 0 {
            return 0;
        }
        let new_gid = usage.remapper.remap(orig_gid);
        usage.new_to_orig.entry(new_gid).or_insert(orig_gid);
        usage.new_to_unicode.entry(new_gid).or_insert(cp);
        new_gid
    }

    pub fn used_face_ids(&self) -> Vec<u16> {
        self.by_face.keys().copied().collect()
    }

    pub(crate) fn face_usage_snapshot(&self, face_id: u16) -> Option<FaceUsageSnapshot> {
        let u = self.by_face.get(&face_id)?;
        // Rebuild an identical remapper in exact new_gid order (0, 1, 2, ...).
        let mut remapper = GlyphRemapper::new();
        for &orig_gid in u.new_to_orig.values() {
            remapper.remap(orig_gid);
        }
        Some(FaceUsageSnapshot {
            remapper,
            new_to_orig: u.new_to_orig.clone(),
            new_to_unicode: u.new_to_unicode.clone(),
        })
    }
}

/// Complete PDF embedding payload for one CJK Type0 font face.
#[derive(Debug, Clone)]
pub struct ExportedPdfFont {
    pub face_id: u16,
    /// `true` for raw CFF stream (`/CIDFontType0` + `/FontFile3 /CIDFontType0C`),
    /// `false` for TrueType (`/CIDFontType2` + `/FontFile2`).
    pub is_cff: bool,
    pub ps_name: String,
    pub ascent: i32,
    pub descent: i32,
    pub cap_height: i32,
    pub bbox: [i32; 4],
    pub italic_angle: i32,
    pub stem_v: i32,
    pub flags: u32,
    pub font_stream: Vec<u8>,
    pub to_unicode_cmap: Vec<u8>,
    pub w_array: Vec<u8>,
}

pub(crate) fn export_pdf_font_with_remapper(
    face_id: u16,
    face_entry: &LoadedFace,
    remapper: &GlyphRemapper,
    new_to_orig: &BTreeMap<u16, u16>,
    new_to_unicode: &BTreeMap<u16, u32>,
) -> Result<ExportedPdfFont, FontError> {
    let face = face_entry.parsed()?;
    let upm = face_entry.units_per_em as f64;
    let scale_1000 = |v: i16| ((v as f64) * 1000.0 / upm).round() as i32;

    // Build /W array keyed by new subset GID (matching <new_gid:04X> Tj in page streams).
    let mut w_str = String::from("[");
    for (&new_gid, &orig_gid) in new_to_orig {
        let adv = face
            .glyph_hor_advance(ttf_parser::GlyphId(orig_gid))
            .map(|a| ((a as f64) * 1000.0 / upm).round() as i32)
            .unwrap_or(1000);
        let _ = write!(w_str, "{new_gid}[{adv}]");
    }
    w_str.push(']');

    // Build /ToUnicode CMap keyed by new subset GID -> UTF-16BE Unicode scalar.
    let cmap = build_tounicode_cmap(new_to_unicode);

    // Subset font using `subsetter`.
    let subset_sfnt = subsetter::subset(&face_entry.data, face_entry.face_index, remapper)
        .map_err(|err| FontError::Subset {
            face_id,
            message: format!("{err:?}"),
        })?;

    // For CFF OpenType fonts (e.g. Fandol OTF, Noto CJK OTF), PDF `/FontFile3`
    // with `/Subtype /CIDFontType0C` requires the raw `CFF ` table bytes, NOT
    // the outer OpenType SFNT container.
    let (is_cff, font_stream) = if face_entry.is_cff {
        let raw_cff = RawFace::parse(&subset_sfnt, 0)
            .ok()
            .and_then(|rf| rf.table(Tag::from_bytes(b"CFF ")))
            .map(|s| s.to_vec())
            .ok_or_else(|| FontError::Subset {
                face_id,
                message: "subsetted CFF OpenType font missing CFF table".to_owned(),
            })?;
        (true, raw_cff)
    } else {
        (false, subset_sfnt)
    };

    Ok(ExportedPdfFont {
        face_id,
        is_cff,
        ps_name: format!("HJFY{:02X}+{}", face_id & 0xFF, face_entry.ps_name),
        ascent: scale_1000(face_entry.ascender),
        descent: scale_1000(face_entry.descender),
        cap_height: scale_1000(face_entry.cap_height),
        bbox: [
            scale_1000(face_entry.bbox[0]),
            scale_1000(face_entry.bbox[1]),
            scale_1000(face_entry.bbox[2]),
            scale_1000(face_entry.bbox[3]),
        ],
        italic_angle: 0,
        stem_v: 80,
        flags: 4, // Symbolic
        font_stream,
        to_unicode_cmap: cmap.into_bytes(),
        w_array: w_str.into_bytes(),
    })
}

/// Builds a PDF `/ToUnicode` CMap stream mapping 16-bit subset GIDs to Unicode
/// scalars (including UTF-16BE surrogate pairs for CJK Extension B–H `U+20000+`).
pub fn build_tounicode_cmap(used_glyphs: &BTreeMap<u16, u32>) -> String {
    let mut out = String::new();
    out.push_str("/CIDInit /ProcSet findresource begin\n");
    out.push_str("12 dict begin\n");
    out.push_str("begincmap\n");
    out.push_str("/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n");
    out.push_str("/CMapName /Adobe-Identity-UCS def\n");
    out.push_str("/CMapType 2 def\n");
    out.push_str("1 begincodespacerange\n");
    out.push_str("<0000> <FFFF>\n");
    out.push_str("endcodespacerange\n");

    let entries: Vec<(u16, u32)> = used_glyphs.iter().map(|(&g, &cp)| (g, cp)).collect();
    for chunk in entries.chunks(100) {
        let _ = writeln!(out, "{} beginbfchar", chunk.len());
        for &(gid, cp) in chunk {
            if let Some(ch) = char::from_u32(cp) {
                let mut utf16 = [0u16; 2];
                let units = ch.encode_utf16(&mut utf16);
                let _ = write!(out, "<{:04X}> <", gid);
                for &u in units.iter() {
                    let _ = write!(out, "{:04X}", u);
                }
                out.push_str(">\n");
            }
        }
        out.push_str("endbfchar\n");
    }

    out.push_str("endcmap\n");
    out.push_str("CMapName currentdict /CMap defineresource pop\n");
    out.push_str("end\n");
    out.push_str("end\n");
    out
}

/// Encodes a PDF string containing UTF-8 non-ASCII bytes (e.g. CJK bookmarks
/// or `/Info` metadata) into a PDF UTF-16BE hex string `<FEFF...>`.
///
/// Handles both:
/// 1. Plain UTF-8 strings (e.g. `\pdfinfo{/Title (原生测试)}`).
/// 2. `hyperref` pdfTeX Unicode bookmark strings starting with `\376\377` where
///    each CJK token was prefixed with `\000` followed by its UTF-8 bytes
///    (e.g. `\376\377\000引\000言`).
///
/// Returns `None` if `raw` is pure ASCII, already binary UTF-16BE (`0xFE 0xFF`),
/// or cannot be decoded.
pub fn encode_pdf_string_utf16be(raw: &[u8]) -> Option<Vec<u8>> {
    if raw.len() >= 2 && raw[0] == 0xFE && raw[1] == 0xFF {
        return None;
    }
    if raw.iter().all(|&b| b < 0x80) {
        return None;
    }

    // Case 1: hyperref pdfTeX octal-escaped UTF-16BE prefix `\376\377...`
    // containing embedded UTF-8 CJK sequences after `\000`.
    if let Some(rest) = raw.strip_prefix(b"\\376\\377") {
        let mut hex = String::with_capacity(6 + rest.len() * 2);
        hex.push_str("<FEFF");
        let mut i = 0;
        while i < rest.len() {
            // Check for `\000` followed by a multi-byte UTF-8 character.
            if rest[i..].starts_with(b"\\000")
                && i + 4 < rest.len()
                && rest[i + 4] >= 0x80
                && let Some((ch, consumed)) = decode_any_utf8(&rest[i + 4..])
            {
                let mut utf16 = [0u16; 2];
                for &u in ch.encode_utf16(&mut utf16).iter() {
                    let _ = write!(hex, "{:04X}", u);
                }
                i += 4 + consumed;
                continue;
            }
            // Direct multi-byte UTF-8 sequence without `\000` prefix.
            if rest[i] >= 0x80
                && let Some((ch, consumed)) = decode_any_utf8(&rest[i..])
            {
                let mut utf16 = [0u16; 2];
                for &u in ch.encode_utf16(&mut utf16).iter() {
                    let _ = write!(hex, "{:04X}", u);
                }
                i += consumed;
                continue;
            }
            // Otherwise decode a single PDF string byte (possibly octal \ddd or escaped).
            let (b, adv) = decode_pdf_literal_byte(&rest[i..]);
            let _ = write!(hex, "{:02X}", b);
            i += adv;
        }
        hex.push('>');
        return Some(hex.into_bytes());
    }

    // Case 2: Plain UTF-8 string.
    let text = std::str::from_utf8(raw).ok()?;
    let mut hex = String::with_capacity(6 + text.len() * 4);
    hex.push_str("<FEFF");
    for unit in text.encode_utf16() {
        let _ = write!(hex, "{:04X}", unit);
    }
    hex.push('>');
    Some(hex.into_bytes())
}

fn decode_any_utf8(bytes: &[u8]) -> Option<(char, usize)> {
    let max_len = bytes.len().min(4);
    for len in 1..=max_len {
        if let Ok(s) = std::str::from_utf8(&bytes[..len])
            && let Some(ch) = s.chars().next()
        {
            return Some((ch, ch.len_utf8()));
        }
    }
    None
}

fn decode_pdf_literal_byte(bytes: &[u8]) -> (u8, usize) {
    if bytes[0] == b'\\' && bytes.len() >= 2 {
        // Octal escape \ddd (1..3 octal digits)
        if (b'0'..=b'7').contains(&bytes[1]) {
            let mut val: u32 = 0;
            let mut count = 0;
            while count < 3
                && 1 + count < bytes.len()
                && (b'0'..=b'7').contains(&bytes[1 + count])
            {
                val = val * 8 + (bytes[1 + count] - b'0') as u32;
                count += 1;
            }
            return ((val & 0xFF) as u8, 1 + count);
        }
        let escaped = match bytes[1] {
            b'n' => b'\n',
            b'r' => b'\r',
            b't' => b'\t',
            b'b' => 0x08,
            b'f' => 0x0C,
            other => other,
        };
        return (escaped, 2);
    }
    (bytes[0], 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_tounicode_cmap_for_bmp_and_ext_b() {
        let mut map = BTreeMap::new();
        map.insert(1, '中' as u32); // U+4E2D
        map.insert(2, 0x20000); // Ext-B surrogate pair D840 DC00
        let cmap = build_tounicode_cmap(&map);
        assert!(cmap.contains("<0001> <4E2D>"));
        assert!(cmap.contains("<0002> <D840DC00>"));
    }

    #[test]
    fn sequential_remapper_allocates_stable_subset_gids() {
        let mut reg = UsedGlyphRegistry::default();
        assert_eq!(reg.mark_used(0, 500, '中' as u32), 1);
        assert_eq!(reg.mark_used(0, 600, '文' as u32), 2);
        assert_eq!(reg.mark_used(0, 500, '中' as u32), 1);
        assert_eq!(reg.mark_used(0, 0, '한' as u32), 0);
    }

    #[test]
    fn encodes_utf8_bookmarks_to_utf16be_hex() {
        assert_eq!(encode_pdf_string_utf16be(b"Introduction"), None);
        assert_eq!(encode_pdf_string_utf16be(&[0xFE, 0xFF, 0x00, 0x41]), None);

        let encoded = encode_pdf_string_utf16be("1 引言".as_bytes()).expect("should encode");
        assert_eq!(String::from_utf8(encoded).unwrap(), "<FEFF003100205F158A00>");
    }
}
