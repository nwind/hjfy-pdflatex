//! Selective CJK UTF-8 decoding and character classification.
//!
//! Only CJK codepoints (Hanzi, Kana, Hangul, CJK punctuation, Fullwidth forms)
//! are intercepted. All ASCII and non-CJK UTF-8 sequences (e.g. Latin accented
//! letters `é`, `ü`, em-dash `—`, `±`, Cyrillic) return `None` so stock
//! pdfLaTeX (`utf8.def`, `T1`/`OT1`/`T2A`, `\DeclareUnicodeCharacter`) handles
//! them with 100% compatibility.

/// Character class used for kinsoku line-breaking and CJK-Latin spacing.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CjkCharClass {
    #[default]
    None = 0,
    Ideograph = 1,
    Kana = 2,
    Hangul = 3,
    OpenPunct = 4,
    ClosePunct = 5,
    MiddlePunct = 6,
    Fullwidth = 7,
}

impl CjkCharClass {
    pub fn is_punctuation(self) -> bool {
        matches!(
            self,
            Self::OpenPunct | Self::ClosePunct | Self::MiddlePunct
        )
    }
}

/// Returns `true` if `cp` should be intercepted by `hjfy-pdflatex` as an
/// atomic CJK character token rather than left as raw 8-bit bytes.
#[inline]
pub fn is_cjk_intercepted(cp: u32) -> bool {
    matches!(
        cp,
        // CJK Radicals Supplement, Kangxi Radicals, Ideographic Description,
        // CJK Symbols and Punctuation, Hiragana, Katakana, Bopomofo,
        // Hangul Compatibility Jamo, Kanbun, Bopomofo Extended, CJK Strokes,
        // Katakana Phonetic Extensions, Enclosed CJK Letters and Months,
        // CJK Compatibility, CJK Unified Ideographs Extension A, Yijing,
        // CJK Unified Ideographs (0x4E00..=0x9FFF)
        0x2E80..=0x9FFF
            // Hangul Jamo
            | 0x1100..=0x11FF
            | 0xA960..=0xA97F
            // Hangul Syllables & Hangul Jamo Extended-B
            | 0xAC00..=0xD7FF
            // CJK Compatibility Ideographs
            | 0xF900..=0xFAFF
            // Vertical Forms, CJK Compatibility Forms, Small Form Variants
            | 0xFE10..=0xFE1F
            | 0xFE30..=0xFE6F
            // Halfwidth and Fullwidth Forms (fullwidth ASCII & CJK punct)
            | 0xFF01..=0xFF60
            | 0xFFE0..=0xFFE6
            // CJK Unified Ideographs Extensions B–H & Compatibility Supplement
            | 0x20000..=0x323AF
    )
}

/// Classifies an intercepted CJK codepoint for kinsoku line-breaking and spacing.
pub fn classify_cjk(cp: u32) -> CjkCharClass {
    if !is_cjk_intercepted(cp) {
        return CjkCharClass::None;
    }

    // Opening brackets / quotes (prohibited at line end - 避尾)
    if matches!(
        cp,
        0x3008 // 〈
        | 0x300A // 《
        | 0x300C // 「
        | 0x300E // 『
        | 0x3010 // 【
        | 0x3014 // 〔
        | 0x3016 // 〖
        | 0x3018 // 〘
        | 0x301A // 〚
        | 0x301D // 〝
        | 0xFF08 // （
        | 0xFF3B // ［
        | 0xFF5B // ｛
        | 0xFF5F // ｟
    ) {
        return CjkCharClass::OpenPunct;
    }

    // Closing brackets, commas, periods, sentence-ending punct (prohibited at line start - 避头)
    if matches!(
        cp,
        0x3001 // 、
        | 0x3002 // 。
        | 0x3005 // 々
        | 0x3009 // 〉
        | 0x300B // 》
        | 0x300D // 」
        | 0x300F // 』
        | 0x3011 // 】
        | 0x3015 // 〕
        | 0x3017 // 〗
        | 0x3019 // 〙
        | 0x301B // 〛
        | 0x301E // 〞
        | 0x301F // 〟
        | 0x30FC // ー (prolonged sound mark)
        | 0xFF01 // ！
        | 0xFF09 // ）
        | 0xFF0C // ，
        | 0xFF0E // ．
        | 0xFF1A // ：
        | 0xFF1B // ；
        | 0xFF1F // ？
        | 0xFF3D // ］
        | 0xFF5D // ｝
        | 0xFF60 // ｠
    ) {
        return CjkCharClass::ClosePunct;
    }

    // Middle / separator punctuation
    if matches!(
        cp,
        0x3000 // Ideographic space
        | 0x30FB // ・
        | 0x301C // 〜
        | 0xFF5E // ～
    ) {
        return CjkCharClass::MiddlePunct;
    }

    if matches!(cp, 0x3040..=0x30FF | 0x31F0..=0x31FF) {
        return CjkCharClass::Kana;
    }

    if matches!(cp, 0x1100..=0x11FF | 0xA960..=0xA97F | 0xAC00..=0xD7FF) {
        return CjkCharClass::Hangul;
    }

    if matches!(cp, 0xFF01..=0xFF60 | 0xFFE0..=0xFFE6) {
        return CjkCharClass::Fullwidth;
    }

    CjkCharClass::Ideograph
}

/// Attempts to decode a single UTF-8 sequence from the start of `bytes`.
///
/// Returns `Some((codepoint, consumed_bytes))` **only** if `bytes` begins with
/// a valid UTF-8 sequence whose Unicode scalar value is in the intercepted CJK
/// ranges. Returns `None` for ASCII, invalid UTF-8, and non-CJK Unicode.
#[inline]
pub fn decode_cjk_utf8(bytes: &[u8]) -> Option<(u32, usize)> {
    let b0 = *bytes.first()?;
    // Fast path: all intercepted CJK codepoints are >= U+1100, which in UTF-8
    // always require 3 or 4 bytes (lead byte >= 0xE1).
    if b0 < 0xE1 {
        return None;
    }

    if (b0 & 0xF0) == 0xE0 {
        if bytes.len() < 3 {
            return None;
        }
        let b1 = bytes[1];
        let b2 = bytes[2];
        if (b1 & 0xC0) != 0x80 || (b2 & 0xC0) != 0x80 {
            return None;
        }
        let cp = (((b0 & 0x0F) as u32) << 12) | (((b1 & 0x3F) as u32) << 6) | ((b2 & 0x3F) as u32);
        // Reject overlong encodings and UTF-16 surrogates.
        if cp < 0x0800 || (0xD800..=0xDFFF).contains(&cp) {
            return None;
        }
        if is_cjk_intercepted(cp) {
            Some((cp, 3))
        } else {
            None
        }
    } else if (b0 & 0xF8) == 0xF0 {
        if bytes.len() < 4 {
            return None;
        }
        let b1 = bytes[1];
        let b2 = bytes[2];
        let b3 = bytes[3];
        if (b1 & 0xC0) != 0x80 || (b2 & 0xC0) != 0x80 || (b3 & 0xC0) != 0x80 {
            return None;
        }
        let cp = (((b0 & 0x07) as u32) << 18)
            | (((b1 & 0x3F) as u32) << 12)
            | (((b2 & 0x3F) as u32) << 6)
            | ((b3 & 0x3F) as u32);
        if !(0x10000..=0x10FFFF).contains(&cp) {
            return None;
        }
        if is_cjk_intercepted(cp) {
            Some((cp, 4))
        } else {
            None
        }
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intercepts_cjk_hanzi_kana_hangul_and_punct() {
        let samples = [
            ("中", 0x4E2D, 3, CjkCharClass::Ideograph),
            ("㐀", 0x3400, 3, CjkCharClass::Ideograph),    // Ext-A
            ("𠀀", 0x20000, 4, CjkCharClass::Ideograph),   // Ext-B
            ("あ", 0x3042, 3, CjkCharClass::Kana),
            ("カ", 0x30AB, 3, CjkCharClass::Kana),
            ("한", 0xD55C, 3, CjkCharClass::Hangul),
            ("《", 0x300A, 3, CjkCharClass::OpenPunct),
            ("。", 0x3002, 3, CjkCharClass::ClosePunct),
            ("，", 0xFF0C, 3, CjkCharClass::ClosePunct),
            ("（", 0xFF08, 3, CjkCharClass::OpenPunct),
            ("Ａ", 0xFF21, 3, CjkCharClass::Fullwidth),
        ];

        for (s, expected_cp, expected_len, expected_class) in samples {
            let res = decode_cjk_utf8(s.as_bytes());
            assert_eq!(res, Some((expected_cp, expected_len)), "sample {s}");
            assert_eq!(classify_cjk(expected_cp), expected_class, "class {s}");
        }
    }

    #[test]
    fn passes_through_ascii_and_non_cjk_utf8() {
        let passthrough = [
            "A", "z", "0", "\\", "é", "ü", "ö", "ß", "α", "β", "—", "–", "“", "”", "±", "×", "≥",
            "↑", "Ж", "Я", "Ключ",
        ];
        for s in passthrough {
            assert_eq!(
                decode_cjk_utf8(s.as_bytes()),
                None,
                "must NOT intercept {s}"
            );
        }
    }

    #[test]
    fn rejects_invalid_or_truncated_utf8() {
        assert_eq!(decode_cjk_utf8(&[]), None);
        assert_eq!(decode_cjk_utf8(&[0xE4, 0xB8]), None); // truncated '中'
        assert_eq!(decode_cjk_utf8(&[0xE4, 0x20, 0xAD]), None); // bad continuation
        assert_eq!(decode_cjk_utf8(&[0xED, 0xA0, 0x80]), None); // surrogate U+D800
        assert_eq!(decode_cjk_utf8(&[0xF0, 0xA0, 0x80]), None); // truncated 4-byte
    }
}
