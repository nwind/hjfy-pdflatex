//! Decodes TeX 8-bit text font slots (OT1, T1/Cork, TS1) and TeX `\accent`
//! combinations back into canonical NFC Unicode text for OOXML output.

/// Detected 8-bit text encoding of a TeX font from its TFM name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TexTextEncoding {
    /// TeX T1 (Cork) encoding (`ec*`, `tc*` excluded, `*8t`, `larm*`, `qx*` fallback).
    T1,
    /// TeX TS1 text companion encoding (`tc*`, `*8c`).
    Ts1,
    /// Classic Computer Modern OT1 encoding (`cmr*`, `cmbx*`, `cmti*`, `cmss*`, `cmtt*`, `*7t`).
    Ot1,
}

pub fn detect_text_encoding(tex_font_name: &str) -> TexTextEncoding {
    let raw_lower = tex_font_name.to_ascii_lowercase();
    let has_t1_hint = raw_lower.ends_with("#t1");
    let lower = raw_lower.trim_end_matches("#t1");
    if lower.starts_with("tc")
        || lower.ends_with("8c")
        || lower.ends_with("9c")
        || lower.contains("-ts1")
        || lower.contains("ts1-")
    {
        return TexTextEncoding::Ts1;
    }
    // Explicit OT1 font names (`*7t`, `*-ot1`, `rm-lm*`/`ss-lm*`/`tt-lm*`, `cm*`) stay OT1
    // even if a surrounding paragraph temporarily has `\f@encoding = T1`.
    if lower.ends_with("7t")
        || lower.contains("-ot1")
        || lower.contains("ot1-")
        || lower.starts_with("rm-lm")
        || lower.starts_with("ss-lm")
        || lower.starts_with("tt-lm")
        || lower.starts_with("cm")
    {
        return TexTextEncoding::Ot1;
    }
    if has_t1_hint
        || lower.starts_with("ec")
        || lower.ends_with("8t")
        || lower.contains("-t1")
        || lower.contains("t1-")
    {
        return TexTextEncoding::T1;
    }
    TexTextEncoding::Ot1
}

fn decode_cjk_utf8_subfont(base: &str, b: u8) -> Option<char> {
    const PREFIXES: &[&str] = &[
        "gbsnu", "gkaiu", "bsmiu", "bkaiu", "cyberb", "songu", "kaiu", "heiu", "fsu", "minu",
        "gothu", "mju", "batang", "dotum",
    ];
    for pfx in PREFIXES {
        if let Some(hex) = base.strip_prefix(pfx)
            && hex.len() == 2
            && let Ok(plane) = u32::from_str_radix(hex, 16)
        {
            let cp = (plane << 8) | (b as u32);
            return char::from_u32(cp);
        }
    }
    None
}

fn is_icon_font(lower: &str) -> bool {
    let base = lower.trim_end_matches("#t1");
    base.starts_with("fa5")
        || base.starts_with("fa6")
        || base.starts_with("fa7")
        || base.starts_with("fa-")
        || base.contains("fontawesome")
        || base.starts_with("academicons")
        || base.starts_with("marvosym")
        || base.starts_with("bbding")
        || base.starts_with("twemoji")
        || base.starts_with("webomints")
        || base.starts_with("fourier-orns")
}

fn is_typewriter_font(lower: &str) -> bool {
    lower.contains("tt")
        || lower.contains("pcr")
        || lower.contains("zi4")
        || lower.contains("mono")
        || lower.starts_with("fvm")
        || lower.starts_with("bvm")
        || lower.contains("courier")
}

/// Decodes a single character emitted from TeX horizontal mode into Unicode.
/// When `is_cjk` is true, `cp` is already a Unicode scalar value.
pub fn decode_text_char(cp: u32, is_cjk: bool, tex_font_name: &str) -> Option<String> {
    if is_cjk || cp >= 0x100 {
        let ch = char::from_u32(cp)?;
        if ch.is_control() {
            return None;
        }
        return Some(ch.to_string());
    }

    let lower = tex_font_name.to_ascii_lowercase();
    let base = lower.trim_end_matches("#t1");
    let b = cp as u8;

    // Text-mode Marvosym (`umvs` / `marvosym`, e.g. `\Letter` = 0x42 'B' -> ✉)
    if base.starts_with("umvs") || base.starts_with("marvosym") {
        let s = match b {
            0x42 => "✉", // \Letter
            0x43 => "☎", // \Telefon
            0x44 => "✆", // \Mobilefone
            0x34 => "✓", // \Checkedbox / \Checkmark
            0x36 => "✗", // \Crossedbox
            0x2A => "★",
            _ => return None,
        };
        return Some(s.to_owned());
    }

    // Text-mode bbding (`bbding10`, e.g. `\Envelope` = 0x29 ')' -> ✉, `\Checkmark` = 0x33 -> ✓)
    if base.starts_with("bbding") {
        let s = match b {
            0x29 => "✉", // \Envelope
            0x2A => "☎", // \Phone
            0x33 => "✓", // \Checkmark
            0x34 => "✔", // \CheckmarkBold
            0x37 => "✗", // \XSolid
            0x38 => "✘", // \XSolidBold
            0x48 => "★",
            0x49 => "☆",
            _ => return None,
        };
        return Some(s.to_owned());
    }

    // Text-mode newtxmath AMSm (`ntxsym`, `ntxbsym`, `txsym`, e.g. `\checkmark` = 0xD8)
    if base.contains("ntxsym") || base.contains("ntxbsym") || base.contains("txsym") {
        let s = match b {
            0xD8 => "✓",
            0x83 => "□",
            0x84 => "■",
            0x86 => "♢",
            0x87 => "♦",
            _ => return None,
        };
        return Some(s.to_owned());
    }

    // Text-mode FontAwesome common semantic icons (`FontAwesome--fontawesometwo` / `fontawesomeone`)
    if base.contains("fontawesometwo") {
        let s = match b {
            0x51 | 0x52 => Some("✉"),                    // \faEnvelopeO / \faEnvelope
            0x1A | 0x1D | 0xCB..=0xCD => Some("✓"),      // \faCheck* / \faCheckCircle*
            0xE9..=0xEB => Some("✗"),                    // \faTimes / \faTimesCircle*
            _ => None,
        };
        if let Some(sym) = s {
            return Some(sym.to_owned());
        }
    }
    if base.contains("fontawesomeone") {
        let s = match b {
            0x10 => Some("✉"), // \faEnvelopeSquare
            0xC4 => Some("✓"), // \faCheckO
            _ => None,
        };
        if let Some(sym) = s {
            return Some(sym.to_owned());
        }
    }

    // Skip proprietary icon fonts (FontAwesome5, Academicons, bbding) so PUA
    // icon slots don't turn into garbled T1 accented letters (`ĂWebsite ğGitHub`).
    if is_icon_font(&lower) {
        return None;
    }

    // CJKutf8 Unicode plane subfonts (`gbsnu20`, `gkaiu20`, `bsmiu20`, `bkaiu20`, `cyberb20`,
    // `songuXX`, `kaiuXX`, etc.) used by `\begin{CJK}{UTF8}{gbsn}` for punctuation/symbols
    // like `“` (gbsnu20 + 0x1C -> U+201C) and `”` (gbsnu20 + 0x1D -> U+201D).
    if let Some(ch) = decode_cjk_utf8_subfont(base, b) {
        return Some(ch.to_string());
    }

    // Fourier ornament fonts (`futrorn`, `futroorn`, `futsorn`, `futsoorn`, e.g. `\warning` = 0x31)
    if base.starts_with("fut") && base.ends_with("orn") {
        let s = match b {
            0x31 => "⚠",
            0x32 => "☞",
            0x33 => "☜",
            _ => return None,
        };
        return Some(s.to_owned());
    }

    // Text-mode Zapf Dingbats (`pzdr`, `pzd`, e.g. IEEEtran compsoc diamond ornament `\char70`)
    if base.starts_with("pzd") || base.contains("ding") {
        return decode_pzd(b).map(str::to_owned);
    }

    // Text-mode AMS extra symbols (`msam`, e.g. `\qed` square `□` = 0x03, `■` = 0x04, `✓` = 0x58)
    // and LaTeX symbols (`lasy`, `\Box` = 0x32).
    if base.starts_with("msam") {
        let s = match b {
            0x03 => "□",
            0x04 => "■",
            0x06 => "♢",
            0x07 => "♦",
            0x58 => "✓",
            _ => return None,
        };
        return Some(s.to_owned());
    }
    if base.starts_with("lasy") {
        return match b {
            0x32 => Some("□".to_owned()),
            0x33 => Some("◇".to_owned()),
            _ => None,
        };
    }

    // Text-mode TeX math symbol fonts (OMS: `cmsy`, `txsy`, `pxsy`, `lmsy`, `ntxsy`, `*7y`,
    // e.g. revtex author footnote markers `†` = 0x79, `‡` = 0x7A, `§` = 0x78, `\textbar` = 0x6A)
    if base.contains("cmsy")
        || base.contains("txsy")
        || base.contains("pxsy")
        || base.contains("lmsy")
        || base.contains("ntxsy")
        || base.ends_with("7y")
    {
        return decode_text_oms(b).map(str::to_owned);
    }

    // Text-mode TeX math italic fonts (OML: `cmmi`, `lmmi`, `txmi`, `pxmi`, `ntxmi`, `*7m`,
    // used by LaTeX OT1 `\textless` = 0x3C `<` and `\textgreater` = 0x3E `>`)
    if base.starts_with("cmmi")
        || base.starts_with("lmmi")
        || base.contains("txmi")
        || base.contains("pxmi")
        || base.ends_with("7m")
    {
        let s = match b {
            0x3A => ".",
            0x3B => ",",
            0x3C => "<",
            0x3D => "/",
            0x3E => ">",
            0x3F => "⋆",
            _ => return ascii_str(b).map(str::to_owned),
        };
        return Some(s.to_owned());
    }

    let enc = detect_text_encoding(tex_font_name);
    let is_tt = is_typewriter_font(base);

    match enc {
        TexTextEncoding::Ot1 => decode_ot1(b, is_tt).map(str::to_owned),
        TexTextEncoding::T1 => decode_t1(b).map(str::to_owned),
        TexTextEncoding::Ts1 => decode_ts1(b).map(str::to_owned),
    }
}

/// Returns true if `(b, encoding)` is an OT1/T1 standalone accent glyph slot
/// typically placed by `makeaccent` right before its base character.
pub fn is_accent_slot(cp: u32, tex_font_name: &str) -> bool {
    if cp >= 0x100 {
        return false;
    }
    let b = cp as u8;
    let lower = tex_font_name.to_ascii_lowercase();
    let base = lower.trim_end_matches("#t1");
    if is_icon_font(&lower)
        || decode_cjk_utf8_subfont(base, b).is_some()
        || (base.starts_with("fut") && base.ends_with("orn"))
        || base.starts_with("umvs")
        || base.starts_with("msam")
        || base.starts_with("lasy")
        || base.starts_with("pzd")
    {
        return false;
    }
    let is_tt = is_typewriter_font(base);
    match detect_text_encoding(tex_font_name) {
        // In OT1 typewriter fonts (cmtt, pcrr7t, lmtt, zi4), 0x20..=0x7E are literal
        // ASCII glyphs (`^`, `_`, `}`, `~`), never standalone combining accents.
        TexTextEncoding::Ot1 if is_tt => {
            matches!(b, 0x12 | 0x13 | 0x14 | 0x15 | 0x16 | 0x17 | 0x18 | 0x7F)
        }
        TexTextEncoding::Ot1 => matches!(
            b,
            0x12 | 0x13 | 0x14 | 0x15 | 0x16 | 0x17 | 0x18 | 0x5E | 0x5F | 0x7D | 0x7E | 0x7F
        ),
        TexTextEncoding::T1 => matches!(b, 0x00..=0x0C),
        TexTextEncoding::Ts1 => false,
    }
}

/// Attempts to compose a TeX `\accent` glyph (`accent_cp` in `accent_font`)
/// with a following base character `base` into NFC Unicode.
pub fn compose_tex_accent(accent_cp: u32, accent_font: &str, base: char) -> Option<String> {
    let enc = detect_text_encoding(accent_font);
    let kind = match (enc, accent_cp as u8) {
        // Acute ´
        (TexTextEncoding::Ot1, 0x13) | (TexTextEncoding::T1, 0x01) => '\u{0301}',
        // Grave `
        (TexTextEncoding::Ot1, 0x12) | (TexTextEncoding::T1, 0x00) => '\u{0300}',
        // Circumflex ^
        (TexTextEncoding::Ot1, 0x5E) | (TexTextEncoding::T1, 0x02) => '\u{0302}',
        // Tilde ~
        (TexTextEncoding::Ot1, 0x7E) | (TexTextEncoding::T1, 0x03) => '\u{0303}',
        // Diaeresis / Umlaut ¨
        (TexTextEncoding::Ot1, 0x7F) | (TexTextEncoding::T1, 0x04) => '\u{0308}',
        // Double acute ˝
        (TexTextEncoding::Ot1, 0x7D) | (TexTextEncoding::T1, 0x05) => '\u{030B}',
        // Ring above ˚
        (TexTextEncoding::Ot1, 0x17) | (TexTextEncoding::T1, 0x06) => '\u{030A}',
        // Caron / Haceck ˇ
        (TexTextEncoding::Ot1, 0x14) | (TexTextEncoding::T1, 0x07) => '\u{030C}',
        // Breve ˘
        (TexTextEncoding::Ot1, 0x15) | (TexTextEncoding::T1, 0x08) => '\u{0306}',
        // Macron ¯
        (TexTextEncoding::Ot1, 0x16) | (TexTextEncoding::T1, 0x09) => '\u{0304}',
        // Dot above ˙
        (TexTextEncoding::Ot1, 0x5F) | (TexTextEncoding::T1, 0x0A) => '\u{0307}',
        // Cedilla ¸
        (TexTextEncoding::Ot1, 0x18) | (TexTextEncoding::T1, 0x0B) => '\u{0327}',
        // Ogonek ˛
        (TexTextEncoding::T1, 0x0C) => '\u{0328}',
        _ => return None,
    };

    // Map dotless i/j back to ASCII i/j before NFC composition.
    let norm_base = match base {
        'ı' => 'i',
        'ȷ' => 'j',
        other => other,
    };

    if let Some(composed) = compose_nfc_pair(norm_base, kind) {
        return Some(composed.to_string());
    }
    let mut s = String::with_capacity(6);
    s.push(norm_base);
    s.push(kind);
    Some(s)
}

fn compose_nfc_pair(base: char, comb: char) -> Option<char> {
    let ch = match (base, comb) {
        // Acute
        ('a', '\u{0301}') => 'á',
        ('A', '\u{0301}') => 'Á',
        ('e', '\u{0301}') => 'é',
        ('E', '\u{0301}') => 'É',
        ('i', '\u{0301}') => 'í',
        ('I', '\u{0301}') => 'Í',
        ('o', '\u{0301}') => 'ó',
        ('O', '\u{0301}') => 'Ó',
        ('u', '\u{0301}') => 'ú',
        ('U', '\u{0301}') => 'Ú',
        ('y', '\u{0301}') => 'ý',
        ('Y', '\u{0301}') => 'Ý',
        ('c', '\u{0301}') => 'ć',
        ('C', '\u{0301}') => 'Ć',
        ('n', '\u{0301}') => 'ń',
        ('s', '\u{0301}') => 'ś',
        ('z', '\u{0301}') => 'ź',
        // Grave
        ('a', '\u{0300}') => 'à',
        ('A', '\u{0300}') => 'À',
        ('e', '\u{0300}') => 'è',
        ('E', '\u{0300}') => 'È',
        ('i', '\u{0300}') => 'ì',
        ('I', '\u{0300}') => 'Ì',
        ('o', '\u{0300}') => 'ò',
        ('O', '\u{0300}') => 'Ò',
        ('u', '\u{0300}') => 'ù',
        ('U', '\u{0300}') => 'Ù',
        // Circumflex
        ('a', '\u{0302}') => 'â',
        ('A', '\u{0302}') => 'Â',
        ('e', '\u{0302}') => 'ê',
        ('E', '\u{0302}') => 'Ê',
        ('i', '\u{0302}') => 'î',
        ('I', '\u{0302}') => 'Î',
        ('o', '\u{0302}') => 'ô',
        ('O', '\u{0302}') => 'Ô',
        ('u', '\u{0302}') => 'û',
        ('U', '\u{0302}') => 'Û',
        // Diaeresis / Umlaut
        ('a', '\u{0308}') => 'ä',
        ('A', '\u{0308}') => 'Ä',
        ('e', '\u{0308}') => 'ë',
        ('E', '\u{0308}') => 'Ë',
        ('i', '\u{0308}') => 'ï',
        ('I', '\u{0308}') => 'Ï',
        ('o', '\u{0308}') => 'ö',
        ('O', '\u{0308}') => 'Ö',
        ('u', '\u{0308}') => 'ü',
        ('U', '\u{0308}') => 'Ü',
        ('y', '\u{0308}') => 'ÿ',
        // Tilde
        ('a', '\u{0303}') => 'ã',
        ('A', '\u{0303}') => 'Ã',
        ('n', '\u{0303}') => 'ñ',
        ('N', '\u{0303}') => 'Ñ',
        ('o', '\u{0303}') => 'õ',
        ('O', '\u{0303}') => 'Õ',
        // Ring above
        ('a', '\u{030A}') => 'å',
        ('A', '\u{030A}') => 'Å',
        ('u', '\u{030A}') => 'ů',
        // Caron
        ('c', '\u{030C}') => 'č',
        ('C', '\u{030C}') => 'Č',
        ('s', '\u{030C}') => 'š',
        ('S', '\u{030C}') => 'Š',
        ('z', '\u{030C}') => 'ž',
        ('Z', '\u{030C}') => 'Ž',
        ('r', '\u{030C}') => 'ř',
        ('e', '\u{030C}') => 'ě',
        // Cedilla
        ('c', '\u{0327}') => 'ç',
        ('C', '\u{0327}') => 'Ç',
        ('s', '\u{0327}') => 'ş',
        ('S', '\u{0327}') => 'Ş',
        // Macron
        ('a', '\u{0304}') => 'ā',
        ('e', '\u{0304}') => 'ē',
        ('i', '\u{0304}') => 'ī',
        ('o', '\u{0304}') => 'ō',
        ('u', '\u{0304}') => 'ū',
        _ => return None,
    };
    Some(ch)
}

fn decode_ot1(b: u8, is_tt: bool) -> Option<&'static str> {
    if is_tt && (0x20..=0x7E).contains(&b) {
        return ascii_str(b);
    }
    match b {
        0x00 => Some("Γ"),
        0x01 => Some("Δ"),
        0x02 => Some("Θ"),
        0x03 => Some("Λ"),
        0x04 => Some("Ξ"),
        0x05 => Some("Π"),
        0x06 => Some("Σ"),
        0x07 => Some("Υ"),
        0x08 => Some("Φ"),
        0x09 => Some("Ψ"),
        0x0A => Some("Ω"),
        0x0B => Some("ff"),
        0x0C => Some("fi"),
        0x0D => Some("fl"),
        0x0E => Some("ffi"),
        0x0F => Some("ffl"),
        0x10 => Some("ı"),
        0x11 => Some("ȷ"),
        0x12 => Some("`"),
        0x13 => Some("´"),
        0x14 => Some("ˇ"),
        0x15 => Some("˘"),
        0x16 => Some("¯"),
        0x17 => Some("˚"),
        0x18 => Some("¸"),
        0x19 => Some("ß"),
        0x1A => Some("æ"),
        0x1B => Some("œ"),
        0x1C => Some("ø"),
        0x1D => Some("Æ"),
        0x1E => Some("Œ"),
        0x1F => Some("Ø"),
        0x22 => Some("”"),
        0x3C => Some("¡"),
        0x3E => Some("¿"),
        0x5C => Some("“"),
        0x5E => Some("^"),
        0x5F => Some("˙"),
        0x60 => Some("‘"),
        0x27 => Some("’"),
        0x7B => Some("–"),
        0x7C => Some("—"),
        0x7D => Some("˝"),
        0x7E => Some("~"),
        0x7F => Some("¨"),
        0x20..=0x7A => ascii_str(b),
        _ => None,
    }
}

fn decode_t1(b: u8) -> Option<&'static str> {
    match b {
        0x00 => Some("`"),
        0x01 => Some("´"),
        0x02 => Some("^"),
        0x03 => Some("~"),
        0x04 => Some("¨"),
        0x05 => Some("˝"),
        0x06 => Some("˚"),
        0x07 => Some("ˇ"),
        0x08 => Some("˘"),
        0x09 => Some("¯"),
        0x0A => Some("˙"),
        0x0B => Some("¸"),
        0x0C => Some("˛"),
        0x0D => Some("‚"),
        0x0E => Some("‹"),
        0x0F => Some("›"),
        0x10 => Some("“"),
        0x11 => Some("”"),
        0x12 => Some("„"),
        0x13 => Some("«"),
        0x14 => Some("»"),
        0x15 => Some("–"),
        0x16 => Some("—"),
        0x17 => None, // compound word mark (invisible)
        0x18 => Some("₀"),
        0x19 => Some("ı"),
        0x1A => Some("ȷ"),
        0x1B => Some("ff"),
        0x1C => Some("fi"),
        0x1D => Some("fl"),
        0x1E => Some("ffi"),
        0x1F => Some("ffl"),
        0x20..=0x7E => ascii_str(b),
        0x7F => Some("-"), // hyphenchar
        // Upper T1 (Cork) Latin Extended-A + Latin-1 Supplement
        0x80 => Some("Ă"),
        0x81 => Some("Ą"),
        0x82 => Some("Ć"),
        0x83 => Some("Č"),
        0x84 => Some("Ď"),
        0x85 => Some("Ě"),
        0x86 => Some("Ę"),
        0x87 => Some("Ğ"),
        0x88 => Some("Ĺ"),
        0x89 => Some("Ľ"),
        0x8A => Some("Ł"),
        0x8B => Some("Ń"),
        0x8C => Some("Ň"),
        0x8D => Some("Ŋ"),
        0x8E => Some("Ő"),
        0x8F => Some("Ŕ"),
        0x90 => Some("Ř"),
        0x91 => Some("Ś"),
        0x92 => Some("Š"),
        0x93 => Some("Ş"),
        0x94 => Some("Ť"),
        0x95 => Some("Ţ"),
        0x96 => Some("Ű"),
        0x97 => Some("Ů"),
        0x98 => Some("Ÿ"),
        0x99 => Some("Ź"),
        0x9A => Some("Ž"),
        0x9B => Some("Ż"),
        0x9C => Some("Ĳ"),
        0x9D => Some("İ"),
        0x9E => Some("đ"),
        0x9F => Some("§"),
        0xA0 => Some("ă"),
        0xA1 => Some("ą"),
        0xA2 => Some("ć"),
        0xA3 => Some("č"),
        0xA4 => Some("ď"),
        0xA5 => Some("ě"),
        0xA6 => Some("ę"),
        0xA7 => Some("ğ"),
        0xA8 => Some("ĺ"),
        0xA9 => Some("ľ"),
        0xAA => Some("ł"),
        0xAB => Some("ń"),
        0xAC => Some("ň"),
        0xAD => Some("ŋ"),
        0xAE => Some("ő"),
        0xAF => Some("ŕ"),
        0xB0 => Some("ř"),
        0xB1 => Some("ś"),
        0xB2 => Some("š"),
        0xB3 => Some("ş"),
        0xB4 => Some("ť"),
        0xB5 => Some("ţ"),
        0xB6 => Some("ű"),
        0xB7 => Some("ů"),
        0xB8 => Some("ÿ"),
        0xB9 => Some("ź"),
        0xBA => Some("ž"),
        0xBB => Some("ż"),
        0xBC => Some("ĳ"),
        0xBD => Some("¡"),
        0xBE => Some("¿"),
        0xBF => Some("£"),
        0xC0 => Some("À"),
        0xC1 => Some("Á"),
        0xC2 => Some("Â"),
        0xC3 => Some("Ã"),
        0xC4 => Some("Ä"),
        0xC5 => Some("Å"),
        0xC6 => Some("Æ"),
        0xC7 => Some("Ç"),
        0xC8 => Some("È"),
        0xC9 => Some("É"),
        0xCA => Some("Ê"),
        0xCB => Some("Ë"),
        0xCC => Some("Ì"),
        0xCD => Some("Í"),
        0xCE => Some("Î"),
        0xCF => Some("Ï"),
        0xD0 => Some("Ð"),
        0xD1 => Some("Ñ"),
        0xD2 => Some("Ò"),
        0xD3 => Some("Ó"),
        0xD4 => Some("Ô"),
        0xD5 => Some("Õ"),
        0xD6 => Some("Ö"),
        0xD7 => Some("Œ"),
        0xD8 => Some("Ø"),
        0xD9 => Some("Ù"),
        0xDA => Some("Ú"),
        0xDB => Some("Û"),
        0xDC => Some("Ü"),
        0xDD => Some("Ý"),
        0xDE => Some("Þ"),
        0xDF => Some("SS"),
        0xE0 => Some("à"),
        0xE1 => Some("á"),
        0xE2 => Some("â"),
        0xE3 => Some("ã"),
        0xE4 => Some("ä"),
        0xE5 => Some("å"),
        0xE6 => Some("æ"),
        0xE7 => Some("ç"),
        0xE8 => Some("è"),
        0xE9 => Some("é"),
        0xEA => Some("ê"),
        0xEB => Some("ë"),
        0xEC => Some("ì"),
        0xED => Some("í"),
        0xEE => Some("î"),
        0xEF => Some("ï"),
        0xF0 => Some("ð"),
        0xF1 => Some("ñ"),
        0xF2 => Some("ò"),
        0xF3 => Some("ó"),
        0xF4 => Some("ô"),
        0xF5 => Some("õ"),
        0xF6 => Some("ö"),
        0xF7 => Some("œ"),
        0xF8 => Some("ø"),
        0xF9 => Some("ù"),
        0xFA => Some("ú"),
        0xFB => Some("û"),
        0xFC => Some("ü"),
        0xFD => Some("ý"),
        0xFE => Some("þ"),
        0xFF => Some("ß"),
    }
}

fn decode_pzd(b: u8) -> Option<&'static str> {
    match b {
        0x33 => Some("✓"),
        0x34 => Some("✔"),
        0x35 => Some("✕"),
        0x36 => Some("✖"),
        0x37 => Some("✗"),
        0x38 => Some("✘"),
        0x46 => Some("❖"),
        0x48 => Some("★"),
        0x49 => Some("☆"),
        0x6C => Some("●"),
        0x6D => Some("❍"),
        0x6E => Some("■"),
        0x75 => Some("◆"),
        _ => None,
    }
}

fn decode_text_oms(b: u8) -> Option<&'static str> {
    match b {
        0x00 => Some("−"),
        0x01 => Some("·"),
        0x02 => Some("×"),
        0x03 => Some("∗"),
        0x04 => Some("÷"),
        0x05 => Some("⋄"),
        0x06 => Some("±"),
        0x07 => Some("∓"),
        0x0E => Some("∘"),
        0x0F => Some("•"),
        0x21 => Some("→"),
        0x20 => Some("←"),
        0x31 => Some("∞"),
        0x62 => Some("⌊"),
        0x63 => Some("⌋"),
        0x64 => Some("⌈"),
        0x65 => Some("⌉"),
        0x66 => Some("{"),
        0x67 => Some("}"),
        0x68 => Some("⟨"),
        0x69 => Some("⟩"),
        0x6A => Some("|"),
        0x6B => Some("‖"),
        0x6E => Some("∖"),
        0x78 => Some("§"),
        0x79 => Some("†"),
        0x7A => Some("‡"),
        0x7B => Some("¶"),
        0x7C => Some("♣"),
        0x7D => Some("♢"),
        0x7E => Some("♡"),
        0x7F => Some("♠"),
        _ => ascii_str(b),
    }
}

fn decode_ts1(b: u8) -> Option<&'static str> {
    match b {
        0x18 => Some("←"),
        0x19 => Some("→"),
        0x24 => Some("$"),
        0x27 => Some("'"),
        0x2A => Some("*"),
        0x2D => Some("-"),
        0x3C => Some("⟨"),
        0x3D => Some("−"),
        0x3E => Some("⟩"),
        0x5E => Some("↑"),
        0x5F => Some("↓"),
        0x84 => Some("†"),
        0x85 => Some("‡"),
        0x87 => Some("‰"),
        0x88 => Some("•"),
        0x89 => Some("℃"),
        0x8B => Some("•"),
        0x97 => Some("™"),
        0x9F => Some("§"),
        0xA2 => Some("¢"),
        0xA3 => Some("£"),
        0xA4 => Some("¤"),
        0xA5 => Some("¥"),
        0xA6 => Some("¦"),
        0xA7 => Some("§"),
        0xA9 => Some("©"),
        0xAA => Some("ª"),
        0xAC => Some("¬"),
        0xAE => Some("®"),
        0xB0 => Some("°"),
        0xB1 => Some("±"),
        0xB2 => Some("²"),
        0xB3 => Some("³"),
        0xB5 => Some("µ"),
        0xB6 => Some("¶"),
        0xB7 => Some("·"),
        0xB9 => Some("¹"),
        0xBA => Some("º"),
        0xBC => Some("¼"),
        0xBD => Some("½"),
        0xBE => Some("¾"),
        0xBF => Some("€"),
        0xD6 => Some("×"),
        0xF6 => Some("÷"),
        _ => ascii_str(b),
    }
}

fn ascii_str(b: u8) -> Option<&'static str> {
    const TABLE: [&str; 95] = [
        " ", "!", "\"", "#", "$", "%", "&", "'", "(", ")", "*", "+", ",", "-", ".", "/", "0", "1",
        "2", "3", "4", "5", "6", "7", "8", "9", ":", ";", "<", "=", ">", "?", "@", "A", "B", "C",
        "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R", "S", "T", "U",
        "V", "W", "X", "Y", "Z", "[", "\\", "]", "^", "_", "`", "a", "b", "c", "d", "e", "f", "g",
        "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r", "s", "t", "u", "v", "w", "x", "y",
        "z", "{", "|", "}", "~",
    ];
    if (0x20..=0x7E).contains(&b) {
        Some(TABLE[(b - 0x20) as usize])
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_t1_ot1_and_accents() {
        assert_eq!(decode_text_char(0xFC, false, "ecrm1000").as_deref(), Some("ü"));
        assert_eq!(decode_text_char(0x16, false, "ecrm1000").as_deref(), Some("—"));
        assert_eq!(decode_text_char(0x7C, false, "cmr10").as_deref(), Some("—"));
        assert_eq!(decode_text_char(0x0C, false, "cmr10").as_deref(), Some("fi"));
        assert_eq!(compose_tex_accent(0x7F, "cmr10", 'u').as_deref(), Some("ü"));
        assert_eq!(compose_tex_accent(0x13, "cmr10", 'e').as_deref(), Some("é"));
        assert_eq!(
            decode_text_char('中' as u32, true, "ecrm1000").as_deref(),
            Some("中")
        );
        // OT1 typewriter fonts treat `_` (0x5F), `^` (0x5E), `}` (0x7D), `~` (0x7E) as literal ASCII
        assert!(!is_accent_slot(b'_' as u32, "cmtt10"));
        assert!(!is_accent_slot(b'^' as u32, "pcrr7t"));
        assert!(!is_accent_slot(b'}' as u32, "cmtt10"));
        assert!(!is_accent_slot(b'~' as u32, "cmtt10"));
        assert!(is_accent_slot(0x5F, "cmr10"));
        assert_eq!(decode_text_char(b'_' as u32, false, "cmtt10").as_deref(), Some("_"));
        // Custom 8-bit T1 fonts (tagged with `#t1` from fontec >= 0x80) decode 0x15 as en-dash, not OT1 breve
        assert!(!is_accent_slot(0x15, "bytesans#t1"));
        assert_eq!(decode_text_char(0x15, false, "bytesans#t1").as_deref(), Some("–"));
        // Explicit OT1 fonts (`rm-lmr10`, `ptmr7t`) stay OT1 even with `#t1`
        assert_eq!(detect_text_encoding("rm-lmr10#t1"), TexTextEncoding::Ot1);
        assert_eq!(detect_text_encoding("ptmr7t#t1"), TexTextEncoding::Ot1);
        assert_eq!(compose_tex_accent(0x13, "rm-lmr10", 'e').as_deref(), Some("é"));
        assert_eq!(decode_text_char(0x7B, false, "ptmr7t").as_deref(), Some("–"));
        // Icon fonts (`fa5*`) are cleanly dropped instead of garbled as T1 letters
        assert_eq!(decode_text_char(0x80, false, "fa5free1#t1"), None);
        assert_eq!(decode_text_char(0xA7, false, "fa5brands0#t1"), None);
        // Text-mode `msam10` QED square and `umvs` (marvosym) \Letter
        assert_eq!(decode_text_char(0x03, false, "msam10").as_deref(), Some("□"));
        assert_eq!(decode_text_char(0x42, false, "umvs").as_deref(), Some("✉"));
        assert_eq!(decode_text_char(0x41, false, "umvs"), None);
        // TS1 oldstyle (`*9c`, e.g. mathpazo/tufte-book `pplr9c`) \copyright 0xA9 -> ©
        assert_eq!(detect_text_encoding("pplr9c#t1"), TexTextEncoding::Ts1);
        assert_eq!(decode_text_char(0xA9, false, "pplr9c#t1").as_deref(), Some("©"));
        // bbding \Envelope (0x29) and newtxmath ntxsym \checkmark (0xD8)
        assert_eq!(decode_text_char(0x29, false, "bbding10").as_deref(), Some("✉"));
        assert_eq!(decode_text_char(0xD8, false, "ntxsym").as_deref(), Some("✓"));
        // FontAwesome6 (`fa6*`) skipped cleanly, and OT1 \textless/\textgreater via OML cmmi9
        assert_eq!(decode_text_char(0x42, false, "fa6free2#t1"), None);
        assert_eq!(decode_text_char(0x3C, false, "cmmi9").as_deref(), Some("<"));
        assert_eq!(decode_text_char(0x3E, false, "cmmi9").as_deref(), Some(">"));
        // TS1 \textminus (0x3D -> −) and arrows
        assert_eq!(decode_text_char(0x3D, false, "tcrm1000").as_deref(), Some("−"));
        assert_eq!(decode_text_char(0x5E, false, "tcrm1000").as_deref(), Some("↑"));
        assert_eq!(decode_text_char(0x5F, false, "tcrm1000").as_deref(), Some("↓"));
        // CJKutf8 subfonts (`gbsnu20`) and Fourier ornaments (`futrorn`)
        assert_eq!(decode_text_char(0x1C, false, "gbsnu20").as_deref(), Some("“"));
        assert_eq!(decode_text_char(0x1D, false, "gbsnu20").as_deref(), Some("”"));
        assert!(!is_accent_slot(0x14, "gbsnu20"));
        assert_eq!(decode_text_char(0x31, false, "futrorn").as_deref(), Some("⚠"));
    }
}
