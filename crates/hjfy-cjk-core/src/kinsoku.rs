//! Kinsoku line-breaking (避头尾禁则) and CJK-Latin spacing glue rules.

use crate::unicode::{CjkCharClass, classify_cjk};

/// TeX penalty value prohibiting a line break (`\nobreak`).
pub const TEX_INF_PENALTY: i32 = 10_000;

/// Glue and penalty action to insert between two adjacent nodes in `pdfTeX`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BreakGlue {
    pub penalty: i32,
    pub glue_width: i32,
    pub glue_stretch: i32,
    pub glue_shrink: i32,
    pub insert_penalty: bool,
    pub insert_glue: bool,
}

/// Computes the penalty and stretchable glue between two adjacent CJK characters.
pub fn inter_cjk_glue(prev_cp: u32, cur_cp: u32, font_size_sp: i32) -> BreakGlue {
    let prev_class = classify_cjk(prev_cp);
    let cur_class = classify_cjk(cur_cp);

    let prohibit_break = prev_class == CjkCharClass::OpenPunct
        || cur_class == CjkCharClass::ClosePunct
        || cur_class == CjkCharClass::MiddlePunct;

    // Small stretch/shrink between CJK characters (matching xeCJK default feel):
    // 0pt plus 0.08em minus 0.02em
    let em = font_size_sp.max(65536); // at least 1pt
    let stretch = (em as i64 * 8 / 100) as i32;
    let shrink = (em as i64 * 2 / 100) as i32;

    if prohibit_break {
        BreakGlue {
            penalty: TEX_INF_PENALTY,
            glue_width: 0,
            glue_stretch: stretch / 2,
            glue_shrink: 0,
            insert_penalty: true,
            insert_glue: true,
        }
    } else {
        BreakGlue {
            penalty: 0,
            glue_width: 0,
            glue_stretch: stretch,
            glue_shrink: shrink,
            insert_penalty: true,
            insert_glue: true,
        }
    }
}

/// Computes the glue between a CJK character and an adjacent Latin/math run.
///
/// Mirrors `xeCJK`'s `CJKecglue`: `0.25em plus 0.125em minus 0.08em`, suppressed
/// when the CJK character is punctuation (e.g. `（hello）`, `你好，world`).
pub fn cjk_latin_glue(cjk_cp: u32, _is_cjk_before_latin: bool, font_size_sp: i32) -> BreakGlue {
    let class = classify_cjk(cjk_cp);
    if class.is_punctuation() {
        return BreakGlue::default();
    }

    let em = font_size_sp.max(65536);
    BreakGlue {
        penalty: 0,
        glue_width: em / 4,
        glue_stretch: em / 8,
        glue_shrink: (em as i64 * 8 / 100) as i32,
        insert_penalty: false,
        insert_glue: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEN_PT: i32 = 10 * 65536;

    #[test]
    fn prohibits_line_break_before_close_punct_and_after_open_punct() {
        let g1 = inter_cjk_glue('中' as u32, '。' as u32, TEN_PT);
        assert!(g1.insert_penalty);
        assert_eq!(g1.penalty, TEX_INF_PENALTY);

        let g2 = inter_cjk_glue('《' as u32, '中' as u32, TEN_PT);
        assert!(g2.insert_penalty);
        assert_eq!(g2.penalty, TEX_INF_PENALTY);

        let g3 = inter_cjk_glue('中' as u32, '文' as u32, TEN_PT);
        assert!(g3.insert_penalty);
        assert_eq!(g3.penalty, 0);
        assert!(g3.glue_stretch > 0);
    }

    #[test]
    fn inserts_cjk_latin_glue_only_for_non_punctuation() {
        let g_han = cjk_latin_glue('中' as u32, true, TEN_PT);
        assert!(g_han.insert_glue);
        assert_eq!(g_han.glue_width, TEN_PT / 4);

        let g_punct = cjk_latin_glue('，' as u32, true, TEN_PT);
        assert!(!g_punct.insert_glue);
    }
}
