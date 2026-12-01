//! Maps TeX math font names + 8-bit character codes (`0..=255`) from `mlist`
//! `math_char` nodes to Unicode math strings and OMML styling variants.

/// OMML `<m:sty>` / `<m:scr>` styling hint for a math run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MathVariant {
    /// Default OMML math italic for Latin letters, upright for digits/operators.
    #[default]
    Default,
    /// Explicit upright roman (`\mathrm`, `\operatorname`, `\sin`, `\cos`).
    Plain,
    /// Explicit bold (`\mathbf`, `\bm`).
    Bold,
    /// Explicit italic (`\mathit`).
    Italic,
    /// Explicit bold-italic (`\boldsymbol`).
    BoldItalic,
    /// Blackboard bold (`\mathbb`, `msbm`).
    DoubleStruck,
    /// Calligraphic / Script (`\mathcal`, `cmsy` A-Z).
    Script,
    /// Fraktur (`\mathfrak`, `eufm`/`eufb`).
    Fraktur,
    /// Sans-serif (`\mathsf`).
    SansSerif,
    /// Monospace (`\mathtt`).
    Monospace,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedMathChar {
    pub text: String,
    pub variant: MathVariant,
}

/// Decodes a TeX `(tex_font_name, char_code, fam)` tuple from a `math_char`
/// field into a Unicode symbol + OMML variant.
pub fn decode_math_char(tex_font_name: &str, code: u8, fam: u8) -> DecodedMathChar {
    let lower = tex_font_name.to_ascii_lowercase();

    // 1a. Blackboard bold alphanumeric fonts (`bbm`, `dsrom`, `dsss`, `bbold`, `fplmbb`):
    // these use ASCII digit/letter slots (e.g. '1' = 0x31 -> 𝟙 U+1D7D9), NOT AMS `msbm`
    // symbol slots (where 0x31 is ∦)! Must run BEFORE `msbm`.
    if lower.starts_with("bbm")
        || lower.starts_with("dsrom")
        || lower.starts_with("dsss")
        || lower.starts_with("bbold")
        || lower.contains("mbb")
    {
        if code.is_ascii_digit() {
            let ds_digit = char::from_u32(0x1D7D8 + u32::from(code - b'0')).unwrap_or('1');
            return DecodedMathChar {
                text: ds_digit.to_string(),
                variant: MathVariant::Plain,
            };
        }
        if code.is_ascii_alphabetic() {
            return DecodedMathChar {
                text: char::from(code).to_string(),
                variant: MathVariant::DoubleStruck,
            };
        }
    }

    // 1b. AMS Blackboard bold & extra symbols (`msbm`)
    if lower.starts_with("msbm")
        && let Some(s) = decode_msbm(code)
    {
        let variant = if code.is_ascii_uppercase() || code == 0x7C {
            MathVariant::DoubleStruck
        } else {
            MathVariant::Plain
        };
        return DecodedMathChar {
            text: s.to_owned(),
            variant,
        };
    }

    // 2. AMS extra symbols (msam)
    if lower.starts_with("msam")
        && let Some(s) = decode_msam(code)
    {
        return DecodedMathChar {
            text: s.to_owned(),
            variant: MathVariant::Plain,
        };
    }

    // 3. Euler Fraktur (eufm / eufb) & Euler Script (eusm / eusb)
    if lower.starts_with("eufm") || lower.starts_with("eufb") {
        let ch = char::from(code);
        if ch.is_ascii_alphanumeric() {
            return DecodedMathChar {
                text: ch.to_string(),
                variant: MathVariant::Fraktur,
            };
        }
    }
    if lower.starts_with("eusm") || lower.starts_with("eusb") {
        let ch = char::from(code);
        if ch.is_ascii_uppercase() {
            return DecodedMathChar {
                text: ch.to_string(),
                variant: MathVariant::Script,
            };
        }
    }

    // 3b. mathabx fonts (`matha*`, `mathx*`)
    if lower.contains("matha")
        && let Some(s) = decode_matha(code)
    {
        return DecodedMathChar {
            text: s.to_owned(),
            variant: MathVariant::Plain,
        };
    }
    if lower.contains("mathx")
        && let Some(s) = decode_mathx(code)
    {
        return DecodedMathChar {
            text: s.to_owned(),
            variant: MathVariant::Plain,
        };
    }

    // 3c. newtxmath lettersA (`txmiaX`, `ntxmia`, `nxlmia`, `z*mia`): must run BEFORE OML (`mi`)!
    if lower.contains("mia")
        && let Some((s, var)) = decode_txmia(&lower, code)
    {
        return DecodedMathChar {
            text: s.to_owned(),
            variant: var,
        };
    }

    // 3d. MnSymbol (`MnSymbolA`..`MnSymbolF`): must run BEFORE generic OMS (`fam == 2`) / OMX (`fam == 3`)!
    if lower.starts_with("mnsymbol") {
        let decoded = if lower.starts_with("mnsymbola") {
            decode_mnsymbol_a(code)
        } else if lower.starts_with("mnsymbolb") {
            decode_mnsymbol_b(code)
        } else if lower.starts_with("mnsymbolc") {
            decode_mnsymbol_c(code)
        } else if lower.starts_with("mnsymbold") {
            decode_mnsymbol_d(code)
        } else if lower.starts_with("mnsymbole") {
            decode_mnsymbol_e(code)
        } else if lower.starts_with("mnsymbolf") {
            decode_mnsymbol_f(code)
        } else {
            None
        };
        if let Some(s) = decoded {
            return DecodedMathChar {
                text: s.to_owned(),
                variant: MathVariant::Plain,
            };
        }
    }

    // 3e. STIX math fonts (`stix-mathrm`, `stix-mathit`, `stix-mathscr`, `stix-mathfrak`,
    //     `stix-mathbb`, `stix-mathcal`, `stix-mathex`, `stix-mathsf`, `stix-mathtt`):
    //     STIX uses custom LS1/LS2 encodings that differ completely from OT1/OML/OMS/OMX.
    if (lower.starts_with("stix-") || lower.starts_with("stix2-"))
        && let Some(decoded) = decode_stix(&lower, code)
    {
        return decoded;
    }

    // 3f. newtxmath AMSm (`ntxsym`, `ntxbsym`, `txsym`): 0x00..=0x7F is msbm, 0x80..=0xFF is msam + 0x80
    //     (e.g. `\checkmark` = 0xD8 = 0x58 + 0x80). Must run BEFORE OMS (`lower.contains("sy")`)!
    if lower.contains("ntxsym") || lower.contains("ntxbsym") || lower.contains("txsym") {
        if code >= 0x80 {
            if let Some(s) = decode_msam(code - 0x80) {
                return DecodedMathChar {
                    text: s.to_owned(),
                    variant: MathVariant::Plain,
                };
            }
        } else if let Some(s) = decode_msbm(code) {
            let var = if code.is_ascii_uppercase() {
                MathVariant::DoubleStruck
            } else {
                MathVariant::Plain
            };
            return DecodedMathChar {
                text: s.to_owned(),
                variant: var,
            };
        }
    }

    // 4. Math extension font (OMX: cmex, lmex, txex, pxex, ntxex, mathex, Berry *7v like mathpazo zplmr7v, or fam 3)
    let is_omx = lower.ends_with("7v")
        || fam == 3
        || (lower.contains("ex")
            && (lower.contains("cm")
                || lower.contains("lm")
                || lower.contains("tx")
                || lower.contains("px")
                || lower.contains("math")));
    if is_omx && let Some(s) = decode_omx(code) {
        return DecodedMathChar {
            text: s.to_owned(),
            variant: MathVariant::Plain,
        };
    }

    // 5. Math symbol font (OMS / newtx LMS: cmsy, lmsy, txsy, txsys, ntxsy, cmbsy, zpsy, Berry *7y)
    if (lower.contains("sy") || lower.contains("zpsy") || lower.ends_with("7y") || fam == 2)
        && let Some((s, var)) = decode_oms(code)
    {
        return DecodedMathChar {
            text: s.to_owned(),
            variant: var,
        };
    }

    // 6. Math italic font (OML: cmmi, lmmi, txmi, ntxmi, cmmib, zpmi, Berry *7m)
    if lower.contains("mi") || lower.contains("zpmi") || lower.ends_with("7m") || fam == 1 {
        let is_bold = lower.contains("mib") || lower.contains("bm");
        if let Some((s, base_var)) = decode_oml(code) {
            let var = if is_bold {
                match base_var {
                    MathVariant::Default | MathVariant::Italic => MathVariant::BoldItalic,
                    _ => MathVariant::Bold,
                }
            } else {
                base_var
            };
            return DecodedMathChar {
                text: s.to_owned(),
                variant: var,
            };
        }
    }

    // 7. Operator / Roman / Bold / Sans / Mono math fonts (fam 0 or explicit math alphabets)
    let variant = if lower.contains("bx") || lower.contains("bf") || lower.contains("bold") || lower.contains("brm") {
        MathVariant::Bold
    } else if lower.contains("tt") || lower.contains("pcr") || lower.contains("zi4") {
        MathVariant::Monospace
    } else if lower.contains("cmss") || lower.contains("lmss") || lower.contains("ecss") || lower.contains("sf") || lower.contains("phv") {
        MathVariant::SansSerif
    } else if lower.contains("cmti")
        || lower.contains("cmsl")
        || lower.contains("ecti")
        || lower.contains("lmti")
        || lower.contains("italic")
        || lower.contains("-it")
        || lower.ends_with("ti")
    {
        MathVariant::Italic
    } else {
        MathVariant::Plain
    };

    if let Some(s) = decode_ot1_math_op(code) {
        return DecodedMathChar {
            text: s.to_owned(),
            variant,
        };
    }

    // Printable ASCII fallback
    if (0x20..=0x7E).contains(&code) {
        return DecodedMathChar {
            text: char::from(code).to_string(),
            variant,
        };
    }

    DecodedMathChar {
        text: String::new(),
        variant: MathVariant::Plain,
    }
}

/// MnSymbolA arrows (`MnSymbolA10`, `MnSymbolA-Bold10`).
fn decode_mnsymbol_a(c: u8) -> Option<&'static str> {
    let s = match c {
        0x00 => "→",
        0x01 => "↑",
        0x02 => "←",
        0x03 => "↓",
        0x04 => "↗",
        0x05 => "↖",
        0x06 => "↙",
        0x07 => "↘",
        0x08 => "⇒",
        0x09 => "⇑",
        0x0A => "⇐",
        0x0B => "⇓",
        0x0C => "⇗",
        0x0D => "⇖",
        0x0E => "⇙",
        0x0F => "⇘",
        0x10 => "↔",
        0x11 => "↕",
        0x14 => "⇔",
        0x15 => "⇕",
        0x18 => "↠",
        0x19 => "↟",
        0x1A => "↞",
        0x1B => "↡",
        0x20 => "↣",
        0x22 => "↢",
        0x28 => "↦",
        0x29 => "↥",
        0x2A => "↤",
        0x2B => "↧",
        0x30 => "↪",
        0x32 => "↩",
        0x40 => "⇀",
        0x41 => "↿",
        0x42 => "↽",
        0x43 => "⇂",
        0x48 => "⇁",
        0x49 => "↾",
        0x4A => "↼",
        0x4B => "⇃",
        0x58 => "⇌",
        0x5C => "⇋",
        0x60 => "⇢",
        0x62 => "⇠",
        0x88 => "⋔",
        0x90 => "⇉",
        0x91 => "⇈",
        0x92 => "⇇",
        0x93 => "⇊",
        0x98 => "⇄",
        0x9C => "⇆",
        0xA0 | 0xA8 => "⇝",
        0xA2 | 0xAA => "⇜",
        0xB0 | 0xB2 => "↭",
        0xB8 | 0xC0 => "↷",
        0xBA | 0xC2 => "↶",
        0xD8 => "⊢",
        0xD9 => "⊥",
        0xDA => "⊣",
        0xDB => "⊤",
        0xE0 => "⊨",
        0xE8 => "⊩",
        0xF0 => "⊫",
        0xF8 | 0xFC => "↻",
        0xFA | 0xFE => "↺",
        _ => return None,
    };
    Some(s)
}

/// MnSymbolB negated arrows (`MnSymbolB10`).
fn decode_mnsymbol_b(c: u8) -> Option<&'static str> {
    let s = match c {
        0x00 => "↛",
        0x02 => "↚",
        0x08 => "⇏",
        0x0A => "⇍",
        0x10 => "↮",
        0x14 => "⇎",
        0xD8 => "⊬",
        0xE0 => "⊭",
        0xE8 => "⊮",
        0xF0 => "⊯",
        _ => return None,
    };
    Some(s)
}

/// MnSymbolC binary operators & symbols (`MnSymbolC10`).
fn decode_mnsymbol_c(c: u8) -> Option<&'static str> {
    let s = match c {
        0x00 => "·",
        0x02 => ":",
        0x05 => "⋯",
        0x06 => "⋮",
        0x07 => "⋰",
        0x08 => "⋱",
        0x0A => "∴",
        0x0C => "∵",
        0x10 => "−",
        0x11 => "∣",
        0x12 => "/",
        0x13 => "∖",
        0x14 => "+",
        0x15 => "×",
        0x16 => "±",
        0x17 => "∓",
        0x18 => "∸",
        0x1C => "÷",
        0x20 => "¬",
        0x23 => "⋊",
        0x25 => "⋉",
        0x26 => "⋈",
        0x2C => "∧",
        0x2D => "∨",
        0x32 => "⋏",
        0x33 => "⋎",
        0x38 => "∪",
        0x39 => "∩",
        0x3A => "⋓",
        0x3B => "⋒",
        0x3E => "⊎",
        0x40 => "⊔",
        0x41 => "⊓",
        0x48 | 0x50 | 0x54 => "▷",
        0x49 | 0x51 | 0x55 => "△",
        0x4A | 0x52 | 0x56 => "◁",
        0x4B | 0x53 | 0x57 => "▽",
        0x4C | 0xC8 => "▶",
        0x4D | 0xC9 => "▲",
        0x4E | 0xCA => "◀",
        0x4F | 0xCB => "▼",
        0x58 => "∘",
        0x59 => "•",
        0x5A | 0x5B => "○",
        0x5C => "⊖",
        0x5E => "⊘",
        0x60 => "⊕",
        0x61 => "⊗",
        0x62 => "⊙",
        0x63 => "⊚",
        0x65 => "⊛",
        0x67 => "∅",
        0x68 | 0x6A | 0x6B => "□",
        0x69 | 0xCC => "■",
        0x6C | 0x6E | 0x6F => "⋄",
        0x6D => "◆",
        0x70 => "⊟",
        0x74 => "⊞",
        0x75 => "⊠",
        0x76 => "⊡",
        0x80 | 0x82 | 0x83 | 0x86 => "⋆",
        0x81 | 0xCD => "★",
        0x87 => "∗",
        0x8C => "∝",
        0x94 => "≬",
        0x96 => "⊥",
        0x97 => "⊤",
        0x98 => "≀",
        0x99 => "∠",
        0x9A => "∡",
        0x9B => "∢",
        0x9C => "′",
        0x9D => "‵",
        0x9E => "∏",
        0x9F => "∐",
        0xA0 => "✓",
        0xA2 => "♢",
        0xA3 => "♡",
        0xA4 => "♠",
        0xA5 => "♣",
        0xA6 => "∀",
        0xA7 => "∃",
        0xA8 => "∄",
        0xA9 => "∇",
        0xAA => "∞",
        0xAB => "∫",
        0xAC => "♭",
        0xAD => "♮",
        0xAE => "♯",
        0xAF => "ℵ",
        0xB0 => "ℶ",
        0xB1 => "ℷ",
        0xB2 => "ℸ",
        0xB3 => "℘",
        0xC3 | 0xC5 | 0xC7 => "◊",
        0xC4 | 0xC6 => "⧫",
        0xD0 => "✠",
        0xDF => "≲",
        0xE0 => "≳",
        0xE1 => "⪅",
        0xE2 => "⪆",
        0xE3 => "⪕",
        0xE4 => "⪖",
        0xE5 => "⋞",
        0xE6 => "⋟",
        0xE7 => "⇛",
        0xE8 => "⇚",
        0xEC => "⋦",
        0xED => "⋧",
        0xEE => "⪉",
        0xEF => "⪊",
        0xF6 => "↱",
        0xF7 => "↰",
        0xF8 => "↬",
        0xF9 => "↫",
        0xFA => "⋋",
        0xFB => "⋌",
        0xFC => "⊪",
        0xFD => "∤",
        0xFE => "∥",
        0xFF => "∦",
        _ => return None,
    };
    Some(s)
}

/// MnSymbolD relations (`MnSymbolD10`).
fn decode_mnsymbol_d(c: u8) -> Option<&'static str> {
    let s = match c {
        0x00 => "=",
        0x01 => "≡",
        0x02 => "∼",
        0x03 => "∽",
        0x04 => "≈",
        0x08 => "≃",
        0x09 => "⋍",
        0x0A => "≂",
        0x0C => "≅",
        0x0E => "≊",
        0x10 => "≏",
        0x12 => "≎",
        0x13 => "≐",
        0x15 => "≑",
        0x16 => "≒",
        0x17 => "≓",
        0x18 => "⌣",
        0x19 => "⌢",
        0x1E => "≍",
        0x3A => "≖",
        0x3B => "≗",
        0x3C => "≜",
        0x3D => "≙",
        0x3E => "∈",
        0x3F => "∋",
        0x40 => "<",
        0x41 => ">",
        0x42 => "≤",
        0x43 => "≥",
        0x44 => "⩽",
        0x45 => "⩾",
        0x46 => "≦",
        0x47 => "≧",
        0x48 => "≶",
        0x49 => "≷",
        0x4A => "⋚",
        0x4B => "⋛",
        0x4C => "⪋",
        0x4D => "⪌",
        0x50 => "≪",
        0x51 => "≫",
        0x52 => "⋘",
        0x53 => "⋙",
        0x54 => "◁",
        0x55 => "▷",
        0x56 => "⊴",
        0x57 => "⊵",
        0x58 => "⊏",
        0x59 => "⊐",
        0x5A | 0x5C => "⊑",
        0x5B | 0x5D => "⊒",
        0x60 => "⊂",
        0x61 => "⊃",
        0x62 => "⊆",
        0x63 => "⊇",
        0x64 => "⫅",
        0x65 => "⫆",
        0x66 => "⋐",
        0x67 => "⋑",
        0x68 => "≺",
        0x69 => "≻",
        0x6A => "⪯",
        0x6B => "⪰",
        0x6C => "≼",
        0x6D => "≽",
        0x6E => "≾",
        0x6F => "≿",
        0x70 => "⪷",
        0x71 => "⪸",
        0x72 => "⋖",
        0x73 => "⋗",
        0x78 => "≠",
        0x79 => "≢",
        0x7A => "≁",
        0x7C => "≉",
        0x80 => "≄",
        0x84 => "≇",
        0xB6 => "∉",
        0xB7 => "∌",
        0xB8 => "≮",
        0xB9 => "≯",
        0xBA | 0xBC => "≰",
        0xBB | 0xBD => "≱",
        0xD2 => "⋢",
        0xD3 => "⋣",
        0xD8 => "⊄",
        0xD9 => "⊅",
        0xDA | 0xDC => "⊈",
        0xDB | 0xDD => "⊉",
        0xE0 => "⊀",
        0xE1 => "⊁",
        0xE2 | 0xE4 => "⋠",
        0xE3 | 0xE5 => "⋡",
        0xF0 => "≨",
        0xF1 => "≩",
        0xF4 | 0xF6 => "⋤",
        0xF5 | 0xF7 => "⋥",
        0xF8 => "⊊",
        0xF9 => "⊋",
        0xFA => "⫋",
        0xFB => "⫌",
        0xFC => "⋨",
        0xFD => "⋩",
        0xFE => "⪹",
        0xFF => "⪺",
        _ => return None,
    };
    Some(s)
}

/// MnSymbolE extensible delimiters (`MnSymbolE10`, OMX encoding).
fn decode_mnsymbol_e(c: u8) -> Option<&'static str> {
    let s = match c {
        0x00..=0x04 => "[",
        0x05..=0x09 => "]",
        0x0A..=0x0E => "⌊",
        0x0F..=0x13 => "⌋",
        0x14..=0x18 => "⌈",
        0x19..=0x1D => "⌉",
        0x1E..=0x22 => "⌜",
        0x23..=0x27 => "⌝",
        0x28..=0x2C => "⌞",
        0x2D..=0x31 => "⌟",
        0x42..=0x46 => "⟦",
        0x47..=0x4B => "⟧",
        0x52..=0x57 => "|",
        0x58..=0x5D => "‖",
        0x60..=0x64 => "⟨",
        0x65..=0x69 => "⟩",
        0x74..=0x78 => "⟪",
        0x79..=0x7D => "⟫",
        0x7E..=0x82 => "/",
        0x83..=0x87 => "∖",
        0x88..=0x8C => "(",
        0x8D..=0x91 => ")",
        0x98..=0x9C => "{",
        0x9D..=0xA1 => "}",
        0xD5 => "↑",
        0xD6 => "↓",
        0xD7 => "↕",
        0xD8 => "⇑",
        0xD9 => "⇓",
        0xDA => "⇕",
        _ => return None,
    };
    Some(s)
}

/// MnSymbolF large operators (`MnSymbolF10`).
fn decode_mnsymbol_f(c: u8) -> Option<&'static str> {
    let s = match c {
        0x04 | 0x05 => "⋀",
        0x06 | 0x07 => "⋁",
        0x1C | 0x1D => "⋂",
        0x1E | 0x1F => "⋃",
        0x24..=0x27 => "⨄",
        0x28 | 0x29 => "⨅",
        0x2A | 0x2B => "⨆",
        0x3E | 0x3F => "⨁",
        0x40 | 0x41 => "⨂",
        0x42 | 0x43 => "⨀",
        0x4C | 0x4D => "∏",
        0x4E | 0x4F => "∐",
        0x50 | 0x51 => "∑",
        0x52 | 0x53 | 0x70 | 0x71 => "∫",
        0x54 | 0x55 => "∬",
        0x56 | 0x57 => "∭",
        0x62 | 0x63 | 0x78 | 0x79 => "∮",
        0x64 | 0x65 | 0x7A | 0x7B => "∯",
        0x86 | 0x87 => "∁",
        _ => return None,
    };
    Some(s)
}

/// Decodes a TeX math delimiter `(fam, code)` into its Unicode delimiter character.
pub fn decode_delimiter(tex_font_name: &str, code: u8, fam: u8) -> Option<String> {
    if code == 0 && fam == 0 {
        return None;
    }
    let decoded = decode_math_char(tex_font_name, code, fam);
    if decoded.text.is_empty() {
        None
    } else {
        Some(decoded.text)
    }
}

/// Decodes an OT1/OML accent character from an `accent_noad` into a Unicode
/// combining/spacing accent string suitable for `<m:accPr><m:chr m:val="..."/>`.
pub fn decode_math_accent(tex_font_name: &str, code: u8, fam: u8) -> String {
    let lower = tex_font_name.to_ascii_lowercase();
    if lower.contains("ex") || fam == 3 {
        match code {
            0x62..=0x64 => return "\u{0302}".to_owned(), // \widehat
            0x65..=0x67 => return "\u{0303}".to_owned(), // \widetilde
            _ => {}
        }
    }
    if lower.contains("mi") || fam == 1 {
        if code == 0x7E {
            return "\u{20D7}".to_owned(); // \vec -> combining right arrow above
        }
        if code == 0x7F {
            return "\u{02D9}".to_owned();
        }
    }
    match code {
        0x12 => "\u{0300}".to_owned(), // \grave
        0x13 => "\u{0301}".to_owned(), // \acute
        0x14 => "\u{030C}".to_owned(), // \check
        0x15 => "\u{0306}".to_owned(), // \breve
        0x16 => "\u{0304}".to_owned(), // \bar
        0x17 => "\u{030A}".to_owned(), // \mathring
        0x5E => "\u{0302}".to_owned(), // \hat
        0x5F => "\u{0307}".to_owned(), // \dot
        0x7E => "\u{0303}".to_owned(), // \tilde
        0x7F => "\u{0308}".to_owned(), // \ddot
        _ => "\u{0302}".to_owned(),
    }
}

fn decode_ot1_math_op(c: u8) -> Option<&'static str> {
    let s = match c {
        0x00 => "Γ",
        0x01 => "Δ",
        0x02 => "Θ",
        0x03 => "Λ",
        0x04 => "Ξ",
        0x05 => "Π",
        0x06 => "Σ",
        0x07 => "Υ",
        0x08 => "Φ",
        0x09 => "Ψ",
        0x0A => "Ω",
        0x21 => "!",
        0x28 => "(",
        0x29 => ")",
        0x2B => "+",
        0x2C => ",",
        0x2D => "-",
        0x2E => ".",
        0x2F => "/",
        0x3A => ":",
        0x3B => ";",
        0x3D => "=",
        0x3F => "?",
        0x5B => "[",
        0x5D => "]",
        _ => return None,
    };
    Some(s)
}

/// OML encoding (`cmmi`, `lmmi`, `txmi`, `ntxmi`).
fn decode_oml(c: u8) -> Option<(&'static str, MathVariant)> {
    let (s, v) = match c {
        0x00 => ("Γ", MathVariant::Italic),
        0x01 => ("Δ", MathVariant::Italic),
        0x02 => ("Θ", MathVariant::Italic),
        0x03 => ("Λ", MathVariant::Italic),
        0x04 => ("Ξ", MathVariant::Italic),
        0x05 => ("Π", MathVariant::Italic),
        0x06 => ("Σ", MathVariant::Italic),
        0x07 => ("Υ", MathVariant::Italic),
        0x08 => ("Φ", MathVariant::Italic),
        0x09 => ("Ψ", MathVariant::Italic),
        0x0A => ("Ω", MathVariant::Italic),
        0x0B => ("α", MathVariant::Default),
        0x0C => ("β", MathVariant::Default),
        0x0D => ("γ", MathVariant::Default),
        0x0E => ("δ", MathVariant::Default),
        0x0F => ("ϵ", MathVariant::Default),
        0x10 => ("ζ", MathVariant::Default),
        0x11 => ("η", MathVariant::Default),
        0x12 => ("θ", MathVariant::Default),
        0x13 => ("ι", MathVariant::Default),
        0x14 => ("κ", MathVariant::Default),
        0x15 => ("λ", MathVariant::Default),
        0x16 => ("μ", MathVariant::Default),
        0x17 => ("ν", MathVariant::Default),
        0x18 => ("ξ", MathVariant::Default),
        0x19 => ("π", MathVariant::Default),
        0x1A => ("ρ", MathVariant::Default),
        0x1B => ("σ", MathVariant::Default),
        0x1C => ("τ", MathVariant::Default),
        0x1D => ("υ", MathVariant::Default),
        0x1E => ("ϕ", MathVariant::Default),
        0x1F => ("χ", MathVariant::Default),
        0x20 => ("ψ", MathVariant::Default),
        0x21 => ("ω", MathVariant::Default),
        0x22 => ("ε", MathVariant::Default),
        0x23 => ("ϑ", MathVariant::Default),
        0x24 => ("ϖ", MathVariant::Default),
        0x25 => ("ϱ", MathVariant::Default),
        0x26 => ("ς", MathVariant::Default),
        0x27 => ("φ", MathVariant::Default),
        0x28 => ("↼", MathVariant::Plain),
        0x29 => ("↽", MathVariant::Plain),
        0x2A => ("⇀", MathVariant::Plain),
        0x2B => ("⇁", MathVariant::Plain),
        0x2C => ("↩", MathVariant::Plain),
        0x2D => ("↪", MathVariant::Plain),
        0x2E => ("▹", MathVariant::Plain),
        0x2F => ("◃", MathVariant::Plain),
        0x3A => (".", MathVariant::Plain),
        0x3B => (",", MathVariant::Plain),
        0x3C => ("<", MathVariant::Plain),
        0x3D => ("/", MathVariant::Plain),
        0x3E => (">", MathVariant::Plain),
        0x3F => ("⋆", MathVariant::Plain),
        0x40 => ("∂", MathVariant::Plain),
        0x5B => ("♭", MathVariant::Plain),
        0x5C => ("♮", MathVariant::Plain),
        0x5D => ("♯", MathVariant::Plain),
        0x5E => ("⌣", MathVariant::Plain),
        0x5F => ("⌢", MathVariant::Plain),
        0x60 => ("ℓ", MathVariant::Default),
        0x7B => ("ı", MathVariant::Default),
        0x7C => ("ȷ", MathVariant::Default),
        0x7D => ("℘", MathVariant::Plain),
        0x7E => ("→", MathVariant::Plain),
        b'A'..=b'Z' | b'a'..=b'z' => {
            return Some((ascii_letter(c), MathVariant::Default));
        }
        b'0'..=b'9' => {
            return Some((ascii_digit(c), MathVariant::Plain));
        }
        _ => return None,
    };
    Some((s, v))
}

/// OMS encoding (`cmsy`, `lmsy`, `txsy`, `ntxsy`).
fn decode_oms(c: u8) -> Option<(&'static str, MathVariant)> {
    if c.is_ascii_uppercase() {
        return Some((ascii_letter(c), MathVariant::Script));
    }
    let s = match c {
        0x00 => "−",
        0x01 => "⋅",
        0x02 => "×",
        0x03 => "∗",
        0x04 => "÷",
        0x05 => "⋄",
        0x06 => "±",
        0x07 => "∓",
        0x08 => "⊕",
        0x09 => "⊖",
        0x0A => "⊗",
        0x0B => "⊘",
        0x0C => "⊙",
        0x0D => "○",
        0x0E => "∘",
        0x0F => "•",
        0x10 => "≍",
        0x11 => "≡",
        0x12 => "⊆",
        0x13 => "⊇",
        0x14 => "≤",
        0x15 => "≥",
        0x16 => "≼",
        0x17 => "≽",
        0x18 => "∼",
        0x19 => "≈",
        0x1A => "⊂",
        0x1B => "⊃",
        0x1C => "≪",
        0x1D => "≫",
        0x1E => "≺",
        0x1F => "≻",
        0x20 => "←",
        0x21 => "→",
        0x22 => "↑",
        0x23 => "↓",
        0x24 => "↔",
        0x25 => "↗",
        0x26 => "↘",
        0x27 => "≃",
        0x28 => "⇐",
        0x29 => "⇒",
        0x2A => "⇑",
        0x2B => "⇓",
        0x2C => "⇔",
        0x2D => "↖",
        0x2E => "↙",
        0x2F => "∝",
        0x30 => "′",
        0x31 => "∞",
        0x32 => "∈",
        0x33 => "∋",
        0x34 => "△",
        0x35 => "▽",
        0x36 => "̸",
        0x37 => "\u{E037}", // \mapstochar sentinel (fused with →/← into ↦/↤/⟼ in omml.rs)
        0x38 => "∀",
        0x39 => "∃",
        0x3A => "¬",
        0x3B => "∅",
        0x3C => "ℜ",
        0x3D => "ℑ",
        0x3E => "⊤",
        0x3F => "⊥",
        0x40 => "ℵ",
        0x5B => "∪",
        0x5C => "∩",
        0x5D => "⊎",
        0x5E => "∧",
        0x5F => "∨",
        0x60 => "⊢",
        0x61 => "⊣",
        0x62 => "⌊",
        0x63 => "⌋",
        0x64 => "⌈",
        0x65 => "⌉",
        0x66 => "{",
        0x67 => "}",
        0x68 => "⟨",
        0x69 => "⟩",
        0x6A => "|",
        0x6B => "‖",
        0x6C => "↕",
        0x6D => "⇕",
        0x6E => "∖",
        0x6F => "≀",
        0x70 => "√",
        0x71 => "∐",
        0x72 => "∇",
        0x73 => "∫",
        0x74 => "⊔",
        0x75 => "⊓",
        0x76 => "⊑",
        0x77 => "⊒",
        0x78 => "§",
        0x79 => "†",
        0x7A => "‡",
        0x7B => "¶",
        0x7C => "♣",
        0x7D => "♢",
        0x7E => "♡",
        0x7F => "♠",
        // newtxmath LMS (`ntxsy` / `txsys`) extended slots >= 0x80
        0x98 => "∏",
        0x99 => "∑",
        0x9A => "∄",
        0x9B | 0x9C => "∅",
        0x9D => "/",
        0xB9 => "(",
        0xBA => ")",
        0xBB => "[",
        0xBC => "]",
        0xC9 => "⟦",
        0xCA => "⟧",
        0xCF => "+",
        0xD7 => "{",
        0xD8 => "}",
        _ => return None,
    };
    Some((s, MathVariant::Plain))
}

/// newtxmath `lettersA` (`txmiaX`, `ntxmia`, `nxlmia`) symbol & upright Greek/Blackboard table.
fn decode_txmia(lower: &str, c: u8) -> Option<(&'static str, MathVariant)> {
    if (132..=157).contains(&c) {
        return Some((ascii_letter(b'A' + (c - 132)), MathVariant::DoubleStruck));
    }
    if (158..=183).contains(&c) {
        return Some((ascii_letter(b'a' + (c - 158)), MathVariant::DoubleStruck));
    }
    if (193..=218).contains(&c) {
        return Some((ascii_letter(b'A' + (c - 193)), MathVariant::DoubleStruck));
    }
    if (225..=250).contains(&c) {
        return Some((ascii_letter(b'a' + (c - 225)), MathVariant::DoubleStruck));
    }
    // Modern newtxmath (`ntxmia`, `nxlmia`, `txmiax`) places blackboard digits 0..9 in slots 43..52
    // (moving `\nsubset`/`\nsupset`/`\notin`/`\notni` to slots 54..57).
    let is_newtx = lower.starts_with("ntx") || lower.starts_with("nxl") || lower.contains("miax");
    if is_newtx && (43..=52).contains(&c) {
        const BB_DIGITS: [&str; 10] = ["𝟘", "𝟙", "𝟚", "𝟛", "𝟜", "𝟝", "𝟞", "𝟟", "𝟠", "𝟡"];
        return Some((BB_DIGITS[(c - 43) as usize], MathVariant::Plain));
    }
    let s = match c {
        0 => "Γ",
        1 => "Δ",
        2 => "Θ",
        3 => "Λ",
        4 => "Ξ",
        5 => "Π",
        6 => "Σ",
        7 => "Υ",
        8 => "Φ",
        9 => "Ψ",
        10 => "Ω",
        11 => "α",
        12 => "β",
        13 => "γ",
        14 => "δ",
        15 => "ϵ",
        16 => "ζ",
        17 => "η",
        18 => "θ",
        19 => "ι",
        20 => "κ",
        21 => "λ",
        22 => "μ",
        23 | 40 => "ν",
        24 => "ξ",
        25 => "π",
        26 => "ρ",
        27 => "σ",
        28 => "τ",
        29 => "υ",
        30 => "ϕ",
        31 => "χ",
        32 => "ψ",
        33 => "ω",
        34 => "ε",
        35 => "ϑ",
        36 => "ϖ",
        37 => "ϱ",
        38 => "ς",
        39 => "φ",
        41 | 42 => "ϰ",
        43 => "∇",
        44 | 54 => "⊄",
        45 | 55 => "⊅",
        46 | 56 => "∉",
        47 | 57 => "∌",
        58 => "≔",
        59 => "≕",
        60 => "≠",
        61 => "=",
        64 => "∂",
        91 => "∀",
        92 => "∃",
        93 => "∄",
        94 => "∅",
        _ => return None,
    };
    Some((s, MathVariant::Plain))
}

/// OMX / newtx LMX encoding (`cmex`, `lmex`, `txex`, `ntxexx`).
fn decode_omx(c: u8) -> Option<&'static str> {
    let s = match c {
        0x00 | 0x10 | 0x12 | 0x20 | 0x30 => "(",
        0x01 | 0x11 | 0x13 | 0x21 | 0x31 => ")",
        0x02 | 0x14 | 0x22 | 0x32 => "[",
        0x03 | 0x15 | 0x23 | 0x33 => "]",
        0x04 | 0x16 | 0x24 | 0x34 => "⌊",
        0x05 | 0x17 | 0x25 | 0x35 => "⌋",
        0x06 | 0x18 | 0x26 | 0x36 => "⌈",
        0x07 | 0x19 | 0x27 | 0x37 => "⌉",
        0x08 | 0x1A | 0x28 | 0x38 | 0x6E => "{",
        0x09 | 0x1B | 0x29 | 0x39 | 0x6F => "}",
        0x0A | 0x1C | 0x2A | 0x3A => "⟨",
        0x0B | 0x1D | 0x2B | 0x3B => "⟩",
        0x0C | 0x3C => "|",
        0x0D | 0x3D => "‖",
        0x0E | 0x1E | 0x2C => "/",
        0x0F | 0x1F | 0x2D => "∖",
        0x46 | 0x47 | 0xC3 => "⊔",
        0x48 | 0x49 | 0x96 => "∮",
        0x4A | 0x4B | 0xC7 => "⨀",
        0x4C | 0x4D | 0xC9 => "⨁",
        0x4E | 0x4F | 0xCB => "⨂",
        0x50 | 0x58 | 0xCD => "∑",
        0x51 | 0x59 | 0xCE => "∏",
        0x52 | 0x5A | 0x98 => "∫",
        0x53 | 0x5B | 0xD0 => "⋃",
        0x54 | 0x5C | 0xD1 => "⋂",
        0x55 | 0x5D | 0xD2 => "⨄",
        0x56 | 0x5E | 0xD3 => "⋀",
        0x57 | 0x5F | 0xD4 => "⋁",
        0x60 | 0x61 | 0xDD => "∐",
        0x70..=0x74 => "√",
        // Horizontal brace-assembly pieces (\braceld, \bracerd, \bracelu, \braceru)
        // used by \upbracefill / \downbracefill; structure is handled via OMML <m:groupChr>.
        0x7A..=0x7D => "",
        _ => return None,
    };
    Some(s)
}

fn decode_matha(c: u8) -> Option<&'static str> {
    let s = match c {
        0x00 => "+",
        0x01 => "−",
        0x02 => "×",
        0x03 => "÷",
        0x04 => "·",
        0x05 => "∘",
        0x06 => "∗",
        0x08 => "±",
        0x09 => "∓",
        0x0A => "⋉",
        0x0B => "⋊",
        0x0C => "⋄",
        0x0D => "•",
        0x0E | 0x0F => "⋆",
        0x10 => "=",
        0x11 => "≡",
        0x12 => "∼",
        0x13 => "≈",
        0x14 => "≃",
        0x15 => "≅",
        0x16 => "≍",
        0x17 => "∣",
        0x18 => "≠",
        0x19 => "≢",
        0x1A => "≁",
        0x1B => "≉",
        0x1C => "≄",
        0x1D => "≇",
        0x1E => "≭",
        0x1F => "∤",
        0x20 => "¬",
        0x38 => "∞",
        0x39 => "∝",
        0x3A => "†",
        0x3B => "‡",
        0x40 => "∀",
        0x44 => "∃",
        0x4A => "⊤",
        0x4B => "⊥",
        0x50 => "∈",
        0x51 => "∋",
        0x52 | 0x54 => "∉",
        0x53 | 0x55 => "∌",
        0x58 => "∩",
        0x59 => "∪",
        0x5A => "⊎",
        0x5B => "⊓",
        0x5C => "⊔",
        0x5E => "∧",
        0x5F => "∨",
        0x60 => "⊕",
        0x61 => "⊖",
        0x62 => "⊗",
        0x63 => "⊘",
        0x64 => "⊙",
        0x70 => "(",
        0x71 => ")",
        0x72 => "[",
        0x73 => "]",
        0x74 => "{",
        0x75 => "}",
        0x76 => "⟦",
        0x77 => "⟧",
        0x78 => "⟨",
        0x79 => "⟩",
        0x7A => "∖",
        0x7B => "/",
        0x7C => "|",
        0x7D => "‖",
        0x80 => "⊂",
        0x81 => "⊃",
        0x84 => "⊆",
        0x85 => "⊇",
        0x88 | 0x90 => "⊊",
        0x89 | 0x91 => "⊋",
        0x8C => "⊆",
        0x8D => "⊇",
        0xA0 => "<",
        0xA1 => ">",
        0xA2 => "≮",
        0xA3 => "≯",
        0xA4 | 0xA8 => "≤",
        0xA5 | 0xA9 => "≥",
        0xA6 | 0xAA => "≰",
        0xA7 | 0xAB => "≱",
        0xAC => "⪇",
        0xAD => "⪈",
        0xAE => "≦",
        0xAF => "≧",
        0xBA => "≶",
        0xBB => "≷",
        0xBC => "⋚",
        0xBD => "⋛",
        0xC0 => "≲",
        0xC1 => "≳",
        0xC6 => "⪅",
        0xC7 => "⪆",
        0xD0 => "←",
        0xD1 => "→",
        0xD2 => "↑",
        0xD3 => "↓",
        0xD4 => "↖",
        0xD5 => "↗",
        0xD6 => "↙",
        0xD7 => "↘",
        0xD8 => "↔",
        0xD9 => "↕",
        0xDA => "↚",
        0xDB => "↛",
        0xDC => "↮",
        _ => return None,
    };
    Some(s)
}

fn decode_mathx(c: u8) -> Option<&'static str> {
    let s = match c {
        0x00..=0x06 => "(",
        0x07 => "|",
        0x08..=0x0E => ")",
        0x0F => "‖",
        0x10..=0x16 => "[",
        0x18..=0x1F => "]",
        0x20..=0x27 => "{",
        0x28..=0x2F => "}",
        0x30..=0x37 => "⟦",
        0x38..=0x3F => "⟧",
        0x40..=0x43 => "⟨",
        0x44..=0x47 => "⟩",
        0x48..=0x4B => "∖",
        0x4C..=0x4F => "/",
        0x50..=0x53 => "⌈",
        0x54..=0x57 => "⌉",
        0x58..=0x5B => "⌊",
        0x5C..=0x5F => "⌋",
        0xB0 => "∑",
        0xB1 => "∏",
        0xB2 => "∐",
        0xB3 => "∫",
        0xB4 => "∬",
        0xB5 => "∭",
        0xB6 => "∮",
        0xB7 => "∯",
        0xC0 => "⨁",
        0xC2 => "⨂",
        0xC4 => "⨀",
        _ => return None,
    };
    Some(s)
}

fn decode_msam(c: u8) -> Option<&'static str> {
    let s = match c {
        0x00 => "⊡",
        0x01 => "⊞",
        0x02 => "⊠",
        0x03 => "□",
        0x04 => "■",
        0x05 => "⋅",
        0x06 => "♢",
        0x07 => "♦",
        0x08 => "↻",
        0x09 => "↺",
        0x0E => "⊴",
        0x0F => "⊵",
        0x10 => "≜",
        0x12 => "⇄",
        0x13 => "⇆",
        0x14 => "⇚",
        0x15 => "⇛",
        0x1A => "↞",
        0x1B => "↠",
        0x1C => "⇆",
        0x1D => "⇄",
        0x20 => "⇝",
        0x21 => "↭",
        0x24 => "⪕",
        0x25 => "⪖",
        0x26 => "≳",
        0x27 => "⪆",
        0x28 => "≶",
        0x29 => "≷",
        0x2A => "⋚",
        0x2B => "≑",
        0x2C => "≜",
        0x2D => "≒",
        0x2E => "≲",
        0x2F => "⪅",
        0x3A => "≒",
        0x3B => "≓",
        0x36 => "⩽",
        0x37 => "⩽",
        0x38 => "⊜",
        0x3E => "⩾",
        0x3F => "⩾",
        0x42 => "⊲",
        0x43 => "⊳",
        0x44 => "⊴",
        0x45 => "⊵",
        0x46 => "★",
        0x48 => "△",
        0x49 => "▽",
        0x4A => "◁",
        0x4B => "▷",
        0x4C => "◀",
        0x4D => "▶",
        0x4E => "▲",
        0x4F => "▼",
        0x50 => "∴",
        0x51 => "∵",
        0x55 => "¥",
        0x58 => "✓",
        0x59 => "⊻",
        0x5A => "⊼",
        0x5B => "⌆",
        0x5C => "∠",
        0x5D => "∡",
        0x5E => "∢",
        0x60 => "∝",
        0x61 => "∼",
        0x62 => "≈",
        0x70 => "⌜",
        0x71 => "⌝",
        0x72 => "®",
        0x73 => "Ⓢ",
        0x78 => "⌞",
        0x79 => "⌟",
        0x7A => "✠",
        0x7D => "⊚",
        0x7E => "⊛",
        0x7F => "⊝",
        _ => return None,
    };
    Some(s)
}

fn decode_msbm(c: u8) -> Option<&'static str> {
    if c.is_ascii_uppercase() {
        return Some(ascii_letter(c));
    }
    let s = match c {
        0x00 => "≰",
        0x01 => "≱",
        0x02 => "≰",
        0x03 => "≱",
        0x04 => "≮",
        0x05 => "≯",
        0x06 => "⊀",
        0x07 => "⊁",
        0x0A => "≨",
        0x0B => "≩",
        0x0C => "⊊",
        0x0D => "⊋",
        0x20 => "⊈",
        0x21 => "⊉",
        0x22 => "⊈",
        0x23 => "⊉",
        0x26 => "⊊",
        0x27 => "⊋",
        0x28 => "⊊",
        0x29 => "⊋",
        0x2E => "≁",
        0x2F => "≇",
        0x30 => "∤",
        0x31 => "∦",
        0x32 => "⊬",
        0x33 => "⊭",
        0x36 => "⋪",
        0x37 => "⋫",
        0x38 => "↚",
        0x39 => "↛",
        0x3A => "⇍",
        0x3B => "⇏",
        0x3C => "⇎",
        0x3D => "↮",
        0x3F => "∅",
        0x40 => "∄",
        0x60 => "Ⅎ",
        0x61 => "⅁",
        0x66 => "℧",
        0x67 => "ð",
        0x68 => "≂",
        0x69 => "ℶ",
        0x6A => "ℷ",
        0x6B => "ℸ",
        0x6C => "⋖",
        0x6D => "⋗",
        0x6E => "⋉",
        0x6F => "⋊",
        0x70 => "∣",
        0x71 => "∥",
        0x72 => "∖",
        0x73 => "∼",
        0x74 => "≈",
        0x75 => "≊",
        0x76 => "⪸",
        0x77 => "⪷",
        0x78 => "↶",
        0x79 => "↷",
        0x7A => "ϝ",
        0x7B => "ϰ",
        0x7C => "k",
        0x7D => "ℏ",
        0x7E => "ℏ",
        0x7F => "∍",
        _ => return None,
    };
    Some(s)
}

fn ascii_letter(c: u8) -> &'static str {
    const UPPER: [&str; 26] = [
        "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R",
        "S", "T", "U", "V", "W", "X", "Y", "Z",
    ];
    const LOWER: [&str; 26] = [
        "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r",
        "s", "t", "u", "v", "w", "x", "y", "z",
    ];
    if c.is_ascii_uppercase() {
        UPPER[(c - b'A') as usize]
    } else if c.is_ascii_lowercase() {
        LOWER[(c - b'a') as usize]
    } else {
        ""
    }
}

fn ascii_digit(c: u8) -> &'static str {
    const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
    if c.is_ascii_digit() {
        DIGITS[(c - b'0') as usize]
    } else {
        ""
    }
}

fn decode_stix(lower: &str, c: u8) -> Option<DecodedMathChar> {
    let is_bold = lower.contains("bold");
    if lower.contains("mathrm") {
        let var = if is_bold {
            MathVariant::Bold
        } else {
            MathVariant::Plain
        };
        if c.is_ascii_alphanumeric() {
            return Some(DecodedMathChar {
                text: char::from(c).to_string(),
                variant: var,
            });
        }
        let s = match c {
            0x00 => "Γ",
            0x01 => "Δ",
            0x02 => "Θ",
            0x03 => "Λ",
            0x04 => "Ξ",
            0x05 => "Π",
            0x06 => "Σ",
            0x07 => "Υ",
            0x08 => "Φ",
            0x09 => "Ψ",
            0x0A => "Ω",
            0x28 => "∇",
            0x2A => "−",
            0x2B => "+",
            0x2C => "±",
            0x2D => "∓",
            0x3A => ":",
            0x3B => ";",
            0x3C => "∗",
            0x3D => "=",
            0x3E => "$",
            0x3F => "?",
            0x40 => "!",
            0x5E => "{",
            0x60 => "}",
            0x7D => "#",
            0x99 => "&",
            0x9A => "@",
            0x9B => "¬",
            0x9C => "·",
            0x9D => "×",
            0x9E => "⪯",
            0x9F => "÷",
            0xA3 => "†",
            0xA4 => "‡",
            0xA8 => "′",
            0xAB => "‵",
            0xC5 => "∀",
            0xC6 => "∁",
            0xC7 => "∃",
            0xC8 => "∄",
            0xC9 => "∅",
            0xCB => "∈",
            0xCC => "∉",
            0xCE => "∋",
            0xD3 => "⪰",
            0xD7 => "∝",
            0xD8 => "∞",
            0xDA => "∠",
            0xDD => "∣",
            0xDF => "∥",
            0xE1 => "∧",
            0xE2 => "∨",
            0xE3 => "∩",
            0xE4 => "∪",
            0xE5 => "∴",
            0xE6 => "∵",
            0xE7 => "∅",
            0xED => "∼",
            0xF1 => "≀",
            0xF4 => "≃",
            0xF6 => "≅",
            0xF9 => "≈",
            0xFE => "≍",
            _ => return None,
        };
        return Some(DecodedMathChar {
            text: s.to_owned(),
            variant: var,
        });
    }
    if lower.contains("mathit") {
        let var = if is_bold {
            MathVariant::BoldItalic
        } else {
            MathVariant::Default
        };
        if c.is_ascii_alphabetic() {
            return Some(DecodedMathChar {
                text: char::from(c).to_string(),
                variant: var,
            });
        }
        let s = match c {
            0x0B => "α",
            0x0C => "β",
            0x0D => "γ",
            0x0E => "δ",
            0x0F => "ϵ",
            0x10 => "ζ",
            0x11 => "η",
            0x12 => "θ",
            0x13 => "ι",
            0x14 => "κ",
            0x15 => "λ",
            0x16 => "μ",
            0x17 => "ν",
            0x18 => "ξ",
            0x19 => "π",
            0x1A => "ρ",
            0x1B => "σ",
            0x1C => "τ",
            0x1D => "υ",
            0x1E => "ϕ",
            0x1F => "χ",
            0x20 => "ψ",
            0x21 => "ω",
            0x22 => "ε",
            0x23 => "ϑ",
            0x24 => "ϖ",
            0x25 => "ϱ",
            0x26 => "ς",
            0x27 => "φ",
            0x29 => "∂",
            0x2A => "ℵ",
            0x2E => "▷",
            0x2F => "◁",
            0x3A => ".",
            0x3B => ",",
            0x3C => "<",
            0x3E => ">",
            0x3F => "⋆",
            0x5B => "♭",
            0x5C => "♮",
            0x5D => "♯",
            0x5E => "⌣",
            0x5F => "⌢",
            0x60 => "ℏ",
            0x7B => "ı",
            0x7C => "ȷ",
            0x7E => "≪",
            0xB8 => "≫",
            0xBF => "≲",
            0xC0 => "≳",
            0xC7 => "≺",
            0xC8 => "≻",
            0xCF => "⊂",
            0xD0 => "⊃",
            0xD3 => "⊆",
            0xD4 => "⊇",
            0xDB => "⊎",
            0xDC => "⊏",
            0xDD => "⊐",
            0xDE => "⊑",
            0xDF => "⊒",
            0xE0 => "⊓",
            0xE1 => "⊔",
            0xE2 => "⊕",
            0xE3 => "⊖",
            0xE4 => "⊗",
            0xE5 => "⊘",
            0xE6 => "⊙",
            0xEF => "⊢",
            0xF0 => "⊣",
            0xF1 => "⊤",
            0xF2 => "⊥",
            0xF4 => "⊨",
            _ => return None,
        };
        let sym_var = if (0x0B..=0x29).contains(&c) {
            var
        } else {
            MathVariant::Plain
        };
        return Some(DecodedMathChar {
            text: s.to_owned(),
            variant: sym_var,
        });
    }
    if lower.contains("mathscr") {
        if c.is_ascii_uppercase() {
            return Some(DecodedMathChar {
                text: char::from(c).to_string(),
                variant: MathVariant::Script,
            });
        }
        let s = match c {
            0x0C => "·",
            0x0E => "⋈",
            0x37 => "⋱",
            0x6C => "ℓ",
            0x7D => "℘",
            _ => return None,
        };
        return Some(DecodedMathChar {
            text: s.to_owned(),
            variant: MathVariant::Plain,
        });
    }
    if lower.contains("mathfrak") {
        if c.is_ascii_alphabetic() {
            return Some(DecodedMathChar {
                text: char::from(c).to_string(),
                variant: MathVariant::Fraktur,
            });
        }
        let s = match c {
            0x04 => "⊥",
            0xE4 => "∖",
            _ => return None,
        };
        return Some(DecodedMathChar {
            text: s.to_owned(),
            variant: MathVariant::Plain,
        });
    }
    if lower.contains("mathbb") {
        if c.is_ascii_alphanumeric() {
            return Some(DecodedMathChar {
                text: char::from(c).to_string(),
                variant: MathVariant::DoubleStruck,
            });
        }
        let s = match c {
            0xCD => "⩽",
            0xCE => "⩾",
            _ => return None,
        };
        return Some(DecodedMathChar {
            text: s.to_owned(),
            variant: MathVariant::Plain,
        });
    }
    if lower.contains("mathcal") {
        if c.is_ascii_uppercase() {
            return Some(DecodedMathChar {
                text: char::from(c).to_string(),
                variant: MathVariant::Script,
            });
        }
        let s = match c {
            0x00 => "∫",
            0x01 => "∬",
            0x02 => "∭",
            0x03 => "∮",
            0x66 => "≤",
            0x67 => "≥",
            0x81 => "≐",
            0x91 => "≠",
            0x92 => "≡",
            _ => return None,
        };
        return Some(DecodedMathChar {
            text: s.to_owned(),
            variant: MathVariant::Plain,
        });
    }
    if lower.contains("mathex") {
        let s = match c {
            0x08 | 0xE2 => "⌊",
            0x09 | 0xE3 => "⌋",
            0x0A | 0xE4 => "⌈",
            0x0B | 0xE5 => "⌉",
            0x0C => "{",
            0x0D => "}",
            0x10 | 0xEA => "⟨",
            0x11 | 0xEB => "⟩",
            0xB1 => "∏",
            0xB2 => "∐",
            0xB3 => "∑",
            0xB4 => "⋀",
            0xB5 => "⋁",
            0xB6 => "⋂",
            0xB7 => "⋃",
            0xBA => "⨀",
            0xBB => "⨁",
            0xBC => "⨂",
            0xBE => "⨄",
            0xC0 => "⨆",
            0xF0 | 0xF3 => "|",
            0xF1 | 0xF4 => "‖",
            _ => return decode_omx(c).map(|s| DecodedMathChar {
                text: s.to_owned(),
                variant: MathVariant::Plain,
            }),
        };
        return Some(DecodedMathChar {
            text: s.to_owned(),
            variant: MathVariant::Plain,
        });
    }
    if lower.contains("mathsf") {
        if c.is_ascii_alphanumeric() {
            return Some(DecodedMathChar {
                text: char::from(c).to_string(),
                variant: MathVariant::SansSerif,
            });
        }
        let s = match c {
            0x2A => "↩",
            0x2B => "↪",
            0x2C => "−",
            0x2D => "=",
            0x3B => "\u{E037}",
            0x7D => "←",
            0x99 => "→",
            0x9B => "↔",
            0x9D => "↖",
            0x9E => "↗",
            0x9F => "↘",
            0xA0 => "↙",
            0xAD => "↦",
            0xD7 => "⇐",
            0xD9 => "⇒",
            0xDB => "⇔",
            _ => return None,
        };
        return Some(DecodedMathChar {
            text: s.to_owned(),
            variant: MathVariant::Plain,
        });
    }
    if lower.contains("mathtt") {
        let s = match c {
            0x02 => "⟵",
            0x03 => "⟶",
            0x04 => "⟷",
            0x05 => "⟸",
            0x06 => "⟹",
            0x07 => "⟺",
            0x09 => "⟼",
            0xB0 => "∐",
            _ if c.is_ascii_alphanumeric() => {
                return Some(DecodedMathChar {
                    text: char::from(c).to_string(),
                    variant: MathVariant::Monospace,
                });
            }
            _ => return None,
        };
        return Some(DecodedMathChar {
            text: s.to_owned(),
            variant: MathVariant::Plain,
        });
    }
    None
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_common_math_fonts() {
        let alpha = decode_math_char("cmmi10", 0x0B, 1);
        assert_eq!(alpha.text, "α");
        let sum = decode_math_char("cmex10", 0x50, 3);
        assert_eq!(sum.text, "∑");
        // Berry-named mathpazo OMX (*7v), OMS (*7y), OML (*7m), and blackboard bold (fplmbb)
        assert_eq!(decode_math_char("zplmr7v", 0x50, 3).text, "∑");
        assert_eq!(decode_math_char("zplmr7v", 0x50, 0).text, "∑");
        assert_eq!(decode_math_char("zplmr7y", 0x00, 0).text, "−");
        assert_eq!(decode_math_char("zplmr7m", 0x0B, 0).text, "α");
        assert_eq!(decode_math_char("fplmbb", b'R', 0).variant, MathVariant::DoubleStruck);
        let real = decode_math_char("msbm10", b'R', 4);
        assert_eq!(real.text, "R");
        assert_eq!(real.variant, MathVariant::DoubleStruck);
        let pm = decode_math_char("cmsy10", 0x06, 2);
        assert_eq!(pm.text, "±");
        // msam10 circled binary operators (\circledcirc = 0x7D, \circledast = 0x7E, \circleddash = 0x7F)
        assert_eq!(decode_math_char("msam10", 0x7D, 4).text, "⊚");
        assert_eq!(decode_math_char("msam10", 0x7E, 4).text, "⊛");
        assert_eq!(decode_math_char("msam10", 0x7F, 4).text, "⊝");
        // msbm10 (\hbar = 0x7E, \hslash = 0x7D, \Bbbk = 0x7C, \smallsetminus = 0x72)
        let hbar = decode_math_char("msbm10", 0x7E, 5);
        assert_eq!(hbar.text, "ℏ");
        assert_eq!(hbar.variant, MathVariant::Plain);
        assert_eq!(decode_math_char("msbm10", 0x7D, 5).text, "ℏ");
        assert_eq!(decode_math_char("msbm10", 0x72, 5).text, "∖");
        assert_eq!(decode_math_char("msbm10", 0x7C, 5).variant, MathVariant::DoubleStruck);
    }

    #[test]
    fn decodes_mnsymbol_fonts() {
        assert_eq!(decode_math_char("MnSymbolA10", 0x00, 4).text, "→");
        assert_eq!(decode_math_char("MnSymbolC10", 0x10, 2).text, "−");
        assert_eq!(decode_math_char("MnSymbolC10", 0x14, 2).text, "+");
        assert_eq!(decode_math_char("MnSymbolC10", 0x59, 2).text, "•");
        assert_eq!(decode_math_char("MnSymbolD10", 0x00, 5).text, "=");
        assert_eq!(decode_math_char("MnSymbolD10", 0x42, 5).text, "≤");
        assert_eq!(decode_math_char("MnSymbolD10", 0x78, 5).text, "≠");
        assert_eq!(decode_math_char("MnSymbolE10", 0x88, 3).text, "(");
        assert_eq!(decode_math_char("MnSymbolE10", 0x8D, 3).text, ")");
        assert_eq!(decode_math_char("MnSymbolF10", 0x51, 2).text, "∑");
        assert_eq!(decode_math_char("ntxmia", 44, 4).text, "𝟙");
        assert_eq!(decode_math_char("txmiaX", 43, 4).text, "𝟘");
        assert_eq!(decode_math_char("ntxmia", 56, 4).text, "∉");
        // newtxmath AMSm (ntxsym): 0xD8 = \checkmark, 0x83 = \square, 0x3F = \varnothing
        assert_eq!(decode_math_char("ntxsym", 0xD8, 2).text, "✓");
        assert_eq!(decode_math_char("ntxsym", 0x83, 2).text, "□");
        assert_eq!(decode_math_char("ntxsym", 0x3F, 2).text, "∅");
        // STIX math fonts (LS1/LS2)
        assert_eq!(decode_math_char("stix-mathrm", 0x9D, 0).text, "×");
        assert_eq!(decode_math_char("stix-mathrm", 0x2C, 0).text, "±");
        assert_eq!(decode_math_char("stix-mathrm", 0x2A, 0).text, "−");
        assert_eq!(decode_math_char("stix-mathrm", 0x3C, 0).text, "∗");
        assert_eq!(decode_math_char("stix-mathrm", 0xA8, 0).text, "′");
        assert_eq!(decode_math_char("stix-mathscr", 0x0C, 2).text, "·");
        assert_eq!(decode_math_char("stix-mathit", 0x14, 1).text, "κ");
        assert_eq!(decode_math_char("stix-mathex", 0xB3, 3).text, "∑");
    }
}
