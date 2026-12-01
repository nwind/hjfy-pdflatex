//! CJK font configuration, auto-discovery, NFSS style classification,
//! and OpenType/TrueType glyph metrics cache.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::RwLock;

use thiserror::Error;
use ttf_parser::Face;

use crate::unicode::{CjkCharClass, classify_cjk};

#[derive(Debug, Error)]
pub enum FontError {
    #[error("no CJK font found; specify --cjk-serif or HJFY_CJK_SERIF")]
    NoFontAvailable,
    #[error("failed to read font file {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to parse OpenType/TrueType font {path} (face {index}): {message}")]
    Parse {
        path: PathBuf,
        index: u32,
        message: String,
    },
    #[error("unknown face id {0}")]
    UnknownFace(u16),
    #[error("font subsetting failed for face {face_id}: {message}")]
    Subset { face_id: u16, message: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CjkLang {
    #[default]
    ZhHans,
    ZhHant,
    Ja,
    Ko,
}

impl CjkLang {
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "zh-hant" | "zh_hant" | "zh-tw" | "zh-hk" | "tc" => Self::ZhHant,
            "ja" | "jp" | "ja-jp" => Self::Ja,
            "ko" | "kr" | "ko-kr" => Self::Ko,
            _ => Self::ZhHans,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CjkFamily {
    Serif,
    Sans,
    Mono,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CjkStyle {
    pub family: CjkFamily,
    pub bold: bool,
    pub italic: bool,
}

impl Default for CjkStyle {
    fn default() -> Self {
        Self {
            family: CjkFamily::Serif,
            bold: false,
            italic: false,
        }
    }
}

/// Specifies a font file path and optional TTC face index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontSpec {
    pub path: PathBuf,
    pub face_index: u32,
}

impl FontSpec {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            face_index: 0,
        }
    }

    pub fn with_index(path: impl Into<PathBuf>, face_index: u32) -> Self {
        Self {
            path: path.into(),
            face_index,
        }
    }
}

/// Configuration for CJK fonts and visual scaling.
#[derive(Debug, Clone)]
pub struct CjkFontConfig {
    pub lang: CjkLang,
    /// Visual scale factor relative to the current Latin TeX font size (default 0.92).
    pub scale: f64,
    pub serif: Option<FontSpec>,
    pub serif_bold: Option<FontSpec>,
    pub sans: Option<FontSpec>,
    pub sans_bold: Option<FontSpec>,
    pub mono: Option<FontSpec>,
    pub italic: Option<FontSpec>,
    pub fallbacks: Vec<FontSpec>,
}

impl Default for CjkFontConfig {
    fn default() -> Self {
        Self {
            lang: CjkLang::ZhHans,
            scale: 0.92,
            serif: None,
            serif_bold: None,
            sans: None,
            sans_bold: None,
            mono: None,
            italic: None,
            fallbacks: Vec::new(),
        }
    }
}

impl CjkFontConfig {
    /// Builds configuration from `HJFY_CJK_*` environment variables, filling
    /// missing slots via TeX Live (Fandol) and system font auto-discovery.
    pub fn from_env_and_defaults() -> Self {
        let mut cfg = Self::default();
        if let Ok(lang) = std::env::var("HJFY_CJK_LANG") {
            cfg.lang = CjkLang::parse(&lang);
        }
        if let Ok(scale) = std::env::var("HJFY_CJK_SCALE")
            && let Ok(val) = scale.trim().parse::<f64>()
            && (0.5..=1.5).contains(&val)
        {
            cfg.scale = val;
        }
        cfg.serif = env_font_spec("HJFY_CJK_SERIF");
        cfg.serif_bold = env_font_spec("HJFY_CJK_SERIF_BOLD");
        cfg.sans = env_font_spec("HJFY_CJK_SANS");
        cfg.sans_bold = env_font_spec("HJFY_CJK_SANS_BOLD");
        cfg.mono = env_font_spec("HJFY_CJK_MONO");
        cfg.italic = env_font_spec("HJFY_CJK_ITALIC");
        cfg.fill_discovered_defaults();
        cfg
    }

    pub fn fill_discovered_defaults(&mut self) {
        let discovered = discover_default_fonts(self.lang);
        if self.serif.is_none() {
            self.serif = discovered.serif;
        }
        if self.serif_bold.is_none() {
            self.serif_bold = discovered.serif_bold;
        }
        if self.sans.is_none() {
            self.sans = discovered.sans;
        }
        if self.sans_bold.is_none() {
            self.sans_bold = discovered.sans_bold;
        }
        if self.mono.is_none() {
            self.mono = discovered.mono;
        }
        if self.italic.is_none() {
            self.italic = discovered.italic;
        }
        if self.fallbacks.is_empty() {
            self.fallbacks = discovered.fallbacks;
        }
    }
}

fn env_font_spec(var: &str) -> Option<FontSpec> {
    let raw = std::env::var(var).ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(FontSpec::new(trimmed))
}

/// Classifies LaTeX NFSS parameters and current TeX font name into a `CjkStyle`.
pub fn classify_nfss(
    nfss_family: &str,
    nfss_series: &str,
    nfss_shape: &str,
    tex_font_name: &str,
) -> CjkStyle {
    let fam = nfss_family.trim().to_ascii_lowercase();
    let ser = nfss_series.trim().to_ascii_lowercase();
    let shp = nfss_shape.trim().to_ascii_lowercase();
    let tf = tex_font_name.trim().to_ascii_lowercase();

    let family = if matches!(fam.as_str(), "cmtt" | "lmtt" | "pcr" | "qcr" | "zi4" | "txtt")
        || fam.contains("tt")
        || fam.contains("mono")
        || fam.contains("inconsolata")
        || fam.contains("sourcecode")
        || tf.contains("tt")
        || tf.contains("pcr")
        || tf.contains("mono")
        || tf.contains("zi4")
    {
        CjkFamily::Mono
    } else if matches!(
        fam.as_str(),
        "cmss" | "lmss" | "phv" | "qhv" | "pag" | "txss" | "sf" | "ugq"
    ) || fam.contains("ss")
        || fam.contains("sf")
        || fam.contains("sans")
        || fam.contains("biolinum")
        || fam.contains("helvet")
        || fam.contains("cabin")
        || fam.contains("lato")
        || fam.contains("roboto")
        || fam.contains("fira")
        || fam.contains("inter")
        || fam.contains("iwona")
        || fam.contains("kurier")
        || tf.starts_with("cmss")
        || tf.starts_with("phv")
        || tf.starts_with("qhv")
        || tf.contains("lmss")
        || tf.contains("biolinum")
        || tf.contains("sans")
    {
        CjkFamily::Sans
    } else {
        CjkFamily::Serif
    };

    let bold = ser.contains('b')
        || ser.contains("sb")
        || ser.contains("eb")
        || tf.contains("bx")
        || tf.contains("bd")
        || tf.contains("bold");

    let italic = shp.contains("it")
        || shp.contains("sl")
        || tf.starts_with("cmti")
        || tf.starts_with("cmsl")
        || tf.contains("italic")
        || tf.contains("slant");

    CjkStyle {
        family,
        bold,
        italic,
    }
}

/// Loaded font bytes and parsed metadata for one physical face.
pub struct LoadedFace {
    pub path: PathBuf,
    pub face_index: u32,
    pub data: Vec<u8>,
    pub units_per_em: u16,
    pub ascender: i16,
    pub descender: i16,
    pub cap_height: i16,
    pub bbox: [i16; 4],
    pub is_cff: bool,
    pub ps_name: String,
}

impl LoadedFace {
    pub fn load(spec: &FontSpec) -> Result<Self, FontError> {
        let data = std::fs::read(&spec.path).map_err(|source| FontError::Io {
            path: spec.path.clone(),
            source,
        })?;
        let face = Face::parse(&data, spec.face_index).map_err(|err| FontError::Parse {
            path: spec.path.clone(),
            index: spec.face_index,
            message: err.to_string(),
        })?;
        let units_per_em = face.units_per_em().max(1);
        let ascender = face.ascender();
        let descender = face.descender();
        let cap_height = face.capital_height().unwrap_or(ascender);
        let gb = face.global_bounding_box();
        let is_cff = face.tables().cff.is_some() || face.tables().cff2.is_some();
        let ps_name = face
            .names()
            .into_iter()
            .find(|n| n.name_id == ttf_parser::name_id::POST_SCRIPT_NAME)
            .and_then(|n| n.to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                spec.path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("HjfyCjkFont")
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                    .collect()
            });

        Ok(Self {
            path: spec.path.clone(),
            face_index: spec.face_index,
            data,
            units_per_em,
            ascender,
            descender,
            cap_height,
            bbox: [gb.x_min, gb.y_min, gb.x_max, gb.y_max],
            is_cff,
            ps_name,
        })
    }

    pub fn parsed(&self) -> Result<Face<'_>, FontError> {
        Face::parse(&self.data, self.face_index).map_err(|err| FontError::Parse {
            path: self.path.clone(),
            index: self.face_index,
            message: err.to_string(),
        })
    }
}

/// Metrics returned to `pdfTeX` when shaping a CJK character node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ShapedChar {
    pub face_id: u16,
    pub glyph_id: u16,
    pub width_sp: i32,
    pub height_sp: i32,
    pub depth_sp: i32,
    pub cjk_class: CjkCharClass,
    pub fake_slant: bool,
    pub found: bool,
}

#[derive(Debug, Clone, Copy)]
struct CachedGlyph {
    face_id: u16,
    glyph_id: u16,
    advance_em: f64,
    ascender_em: f64,
    descender_em: f64,
    fake_slant: bool,
    found: bool,
}

/// Loaded collection of CJK faces and lookup caches.
pub struct FontStore {
    scale: f64,
    faces: Vec<LoadedFace>,
    style_to_face: HashMap<CjkStyle, (u16, bool)>,
    fallback_faces: Vec<u16>,
    glyph_cache: RwLock<HashMap<(CjkStyle, u32), CachedGlyph>>,
}

impl FontStore {
    pub fn load(config: CjkFontConfig) -> Result<Self, FontError> {
        let mut faces: Vec<LoadedFace> = Vec::new();
        let mut path_map: HashMap<(PathBuf, u32), u16> = HashMap::new();

        let mut intern = |spec: &FontSpec| -> Result<u16, FontError> {
            let key = (spec.path.clone(), spec.face_index);
            if let Some(&id) = path_map.get(&key) {
                return Ok(id);
            }
            let loaded = LoadedFace::load(spec)?;
            let id = faces.len() as u16;
            faces.push(loaded);
            path_map.insert(key, id);
            Ok(id)
        };

        let serif_id = match &config.serif {
            Some(spec) => intern(spec)?,
            None => return Err(FontError::NoFontAvailable),
        };
        let serif_bold_id = config
            .serif_bold
            .as_ref()
            .and_then(|s| intern(s).ok())
            .unwrap_or(serif_id);
        let sans_id = config
            .sans
            .as_ref()
            .and_then(|s| intern(s).ok())
            .unwrap_or(serif_id);
        let sans_bold_id = config
            .sans_bold
            .as_ref()
            .and_then(|s| intern(s).ok())
            .unwrap_or(sans_id);
        let mono_id = config
            .mono
            .as_ref()
            .and_then(|s| intern(s).ok())
            .unwrap_or(sans_id);
        let italic_opt = config.italic.as_ref().and_then(|s| intern(s).ok());

        let mut style_to_face = HashMap::new();
        // Serif
        style_to_face.insert(
            CjkStyle {
                family: CjkFamily::Serif,
                bold: false,
                italic: false,
            },
            (serif_id, false),
        );
        style_to_face.insert(
            CjkStyle {
                family: CjkFamily::Serif,
                bold: true,
                italic: false,
            },
            (serif_bold_id, false),
        );
        style_to_face.insert(
            CjkStyle {
                family: CjkFamily::Serif,
                bold: false,
                italic: true,
            },
            match italic_opt {
                Some(id) => (id, false),
                None => (serif_id, true),
            },
        );
        style_to_face.insert(
            CjkStyle {
                family: CjkFamily::Serif,
                bold: true,
                italic: true,
            },
            (serif_bold_id, true),
        );

        // Sans
        style_to_face.insert(
            CjkStyle {
                family: CjkFamily::Sans,
                bold: false,
                italic: false,
            },
            (sans_id, false),
        );
        style_to_face.insert(
            CjkStyle {
                family: CjkFamily::Sans,
                bold: true,
                italic: false,
            },
            (sans_bold_id, false),
        );
        style_to_face.insert(
            CjkStyle {
                family: CjkFamily::Sans,
                bold: false,
                italic: true,
            },
            (sans_id, true),
        );
        style_to_face.insert(
            CjkStyle {
                family: CjkFamily::Sans,
                bold: true,
                italic: true,
            },
            (sans_bold_id, true),
        );

        // Mono
        for bold in [false, true] {
            for italic in [false, true] {
                style_to_face.insert(
                    CjkStyle {
                        family: CjkFamily::Mono,
                        bold,
                        italic,
                    },
                    (mono_id, italic),
                );
            }
        }

        let mut fallback_faces = Vec::new();
        for fb in &config.fallbacks {
            if let Ok(id) = intern(fb)
                && !fallback_faces.contains(&id)
            {
                fallback_faces.push(id);
            }
        }
        // Always include serif_id as last-resort fallback.
        if !fallback_faces.contains(&serif_id) {
            fallback_faces.push(serif_id);
        }

        Ok(Self {
            scale: config.scale,
            faces,
            style_to_face,
            fallback_faces,
            glyph_cache: RwLock::new(HashMap::new()),
        })
    }

    pub fn face(&self, face_id: u16) -> Option<&LoadedFace> {
        self.faces.get(face_id as usize)
    }

    pub fn shape_char(&self, cp: u32, font_size_sp: i32, style: CjkStyle) -> ShapedChar {
        let cjk_class = classify_cjk(cp);
        let cached = self.lookup_or_resolve(style, cp);

        let effective_em = (font_size_sp.max(65536) as f64) * self.scale;
        let width_sp = (cached.advance_em * effective_em).round() as i32;
        let height_sp = (cached.ascender_em * effective_em).round().max(0.0) as i32;
        let depth_sp = (cached.descender_em * effective_em).round().max(0.0) as i32;

        ShapedChar {
            face_id: cached.face_id,
            glyph_id: cached.glyph_id,
            width_sp,
            height_sp,
            depth_sp,
            cjk_class,
            fake_slant: cached.fake_slant,
            found: cached.found,
        }
    }

    fn lookup_or_resolve(&self, style: CjkStyle, cp: u32) -> CachedGlyph {
        if let Ok(guard) = self.glyph_cache.read()
            && let Some(&hit) = guard.get(&(style, cp))
        {
            return hit;
        }

        let (primary_id, fake_slant) = self
            .style_to_face
            .get(&style)
            .copied()
            .unwrap_or((0, style.italic));

        let ch = char::from_u32(cp);
        let resolved = ch
            .and_then(|c| self.try_face(primary_id, c, fake_slant))
            .or_else(|| {
                ch.and_then(|c| {
                    self.fallback_faces
                        .iter()
                        .copied()
                        .filter(|&id| id != primary_id)
                        .find_map(|id| self.try_face(id, c, fake_slant))
                })
            })
            .unwrap_or(CachedGlyph {
                face_id: primary_id,
                glyph_id: 0,
                advance_em: 1.0,
                ascender_em: 0.88,
                descender_em: 0.12,
                fake_slant,
                found: false,
            });

        if let Ok(mut guard) = self.glyph_cache.write() {
            guard.insert((style, cp), resolved);
        }
        resolved
    }

    fn try_face(&self, face_id: u16, ch: char, fake_slant: bool) -> Option<CachedGlyph> {
        let entry = self.faces.get(face_id as usize)?;
        let face = entry.parsed().ok()?;
        let gid = face.glyph_index(ch)?;
        if gid.0 == 0 {
            return None;
        }
        let upm = entry.units_per_em as f64;
        let advance = face
            .glyph_hor_advance(gid)
            .map(|a| a as f64 / upm)
            .unwrap_or(1.0);
        let asc = (entry.ascender.max(0) as f64 / upm).min(1.0);
        let desc = ((-entry.descender).max(0) as f64 / upm).min(0.4);
        Some(CachedGlyph {
            face_id,
            glyph_id: gid.0,
            advance_em: advance,
            ascender_em: asc,
            descender_em: desc,
            fake_slant,
            found: true,
        })
    }
}

struct DiscoveredFonts {
    serif: Option<FontSpec>,
    serif_bold: Option<FontSpec>,
    sans: Option<FontSpec>,
    sans_bold: Option<FontSpec>,
    mono: Option<FontSpec>,
    italic: Option<FontSpec>,
    fallbacks: Vec<FontSpec>,
}

fn discover_default_fonts(lang: CjkLang) -> DiscoveredFonts {
    // 1. Try TeX Live kpsewhich for Fandol (always present in standard TeX Live).
    let fandol_song = kpsewhich_font("FandolSong-Regular.otf");
    let fandol_song_b = kpsewhich_font("FandolSong-Bold.otf");
    let fandol_hei = kpsewhich_font("FandolHei-Regular.otf");
    let fandol_hei_b = kpsewhich_font("FandolHei-Bold.otf");
    let fandol_kai = kpsewhich_font("FandolKai-Regular.otf");

    // 2. Try Noto CJK in common system directories (preferred when installed).
    let noto_tag = match lang {
        CjkLang::ZhHans => "SC",
        CjkLang::ZhHant => "TC",
        CjkLang::Ja => "JP",
        CjkLang::Ko => "KR",
    };
    let noto_serif = find_system_font(&[
        &format!("NotoSerifCJK{}-Regular.otf", noto_tag.to_ascii_lowercase()),
        &format!("NotoSerifCJK-{}-Regular.otf", noto_tag),
        "NotoSerifCJK-Regular.ttc",
    ]);
    let noto_serif_b = find_system_font(&[
        &format!("NotoSerifCJK{}-Bold.otf", noto_tag.to_ascii_lowercase()),
        &format!("NotoSerifCJK-{}-Bold.otf", noto_tag),
        "NotoSerifCJK-Bold.ttc",
    ]);
    let noto_sans = find_system_font(&[
        &format!("NotoSansCJK{}-Regular.otf", noto_tag.to_ascii_lowercase()),
        &format!("NotoSansCJK-{}-Regular.otf", noto_tag),
        "NotoSansCJK-Regular.ttc",
    ]);
    let noto_sans_b = find_system_font(&[
        &format!("NotoSansCJK{}-Bold.otf", noto_tag.to_ascii_lowercase()),
        &format!("NotoSansCJK-{}-Bold.otf", noto_tag),
        "NotoSansCJK-Bold.ttc",
    ]);

    // 3. OS native fallbacks.
    let os_serif = find_system_font(&[
        "Songti.ttc",
        "STSong.ttf",
        "SimSun.ttf",
        "simsun.ttc",
        "Hiragino Mincho ProN.ttc",
        "AppleMyungjo.ttf",
    ]);
    let os_sans = find_system_font(&[
        "PingFang.ttc",
        "STHeiti Medium.ttc",
        "Hiragino Sans GB.ttc",
        "msyh.ttc",
        "simhei.ttf",
        "Arial Unicode.ttf",
    ]);

    let os_ko = find_system_font(&[
        "AppleSDGothicNeo.ttc",
        "AppleMyungjo.ttf",
        "malgun.ttf",
        "batang.ttc",
        "NotoSansCJKkr-Regular.otf",
        "NotoSerifCJKkr-Regular.otf",
    ]);
    let os_unicode = find_system_font(&["Arial Unicode.ttf"]);

    let serif = noto_serif.or(fandol_song.clone()).or(os_serif.clone());
    let serif_bold = noto_serif_b.or(fandol_song_b).or(fandol_hei.clone());
    let sans = noto_sans.or(fandol_hei).or(os_sans.clone());
    let sans_bold = noto_sans_b.or(fandol_hei_b).or(sans.clone());
    let mono = sans.clone();
    let italic = fandol_kai;

    let mut fallbacks = Vec::new();
    for cand in [fandol_song, os_serif, os_sans, os_ko, os_unicode]
        .into_iter()
        .flatten()
    {
        if !fallbacks.contains(&cand) {
            fallbacks.push(cand);
        }
    }

    DiscoveredFonts {
        serif,
        serif_bold,
        sans,
        sans_bold,
        mono,
        italic,
        fallbacks,
    }
}

fn kpsewhich_font(filename: &str) -> Option<FontSpec> {
    let out = Command::new("kpsewhich").arg(filename).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let path_str = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if path_str.is_empty() {
        return None;
    }
    let p = PathBuf::from(path_str);
    if p.is_file() {
        Some(FontSpec::new(p))
    } else {
        None
    }
}

fn find_system_font(filenames: &[&str]) -> Option<FontSpec> {
    let dirs: Vec<PathBuf> = system_font_dirs();
    for name in filenames {
        for dir in &dirs {
            let p = dir.join(name);
            if p.is_file() {
                return Some(FontSpec::new(p));
            }
        }
    }
    None
}

fn system_font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(home) = std::env::var("HOME") {
        dirs.push(Path::new(&home).join("Library/Fonts"));
        dirs.push(Path::new(&home).join(".local/share/fonts"));
        dirs.push(Path::new(&home).join(".fonts"));
    }
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        dirs.push(Path::new(&local_app_data).join(r"Microsoft\Windows\Fonts"));
    }
    if let Ok(windir) = std::env::var("WINDIR") {
        dirs.push(Path::new(&windir).join("Fonts"));
    }
    dirs.push(PathBuf::from("/Library/Fonts"));
    dirs.push(PathBuf::from("/System/Library/Fonts"));
    dirs.push(PathBuf::from("/System/Library/Fonts/Supplemental"));
    dirs.push(PathBuf::from("/usr/share/fonts/opentype/noto"));
    dirs.push(PathBuf::from("/usr/share/fonts/noto-cjk"));
    dirs.push(PathBuf::from("/usr/share/fonts"));
    dirs.push(PathBuf::from(r"C:\Windows\Fonts"));
    dirs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_nfss_styles() {
        assert_eq!(
            classify_nfss("cmr", "m", "n", "cmr10"),
            CjkStyle {
                family: CjkFamily::Serif,
                bold: false,
                italic: false,
            }
        );
        assert_eq!(
            classify_nfss("cmr", "bx", "n", "cmbx12"),
            CjkStyle {
                family: CjkFamily::Serif,
                bold: true,
                italic: false,
            }
        );
        assert_eq!(
            classify_nfss("phv", "b", "it", "phvbo8t"),
            CjkStyle {
                family: CjkFamily::Sans,
                bold: true,
                italic: true,
            }
        );
        assert_eq!(
            classify_nfss("lmtt", "m", "n", "ec-lmtt10"),
            CjkStyle {
                family: CjkFamily::Mono,
                bold: false,
                italic: false,
            }
        );
    }

    #[test]
    fn discovers_and_shapes_cjk_if_system_font_present() {
        let cfg = CjkFontConfig::from_env_and_defaults();
        if cfg.serif.is_none() {
            return; // skip on minimal CI containers with no fonts
        }
        let store = FontStore::load(cfg).expect("load discovered CJK font");
        let shaped = store.shape_char('中' as u32, 10 * 65536, CjkStyle::default());
        assert!(shaped.found);
        assert!(shaped.glyph_id > 0);
        assert!(shaped.width_sp > 0);
        assert!(shaped.height_sp > 0);
    }
}
