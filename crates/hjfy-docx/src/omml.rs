//! Translates `MathNode` ASTs into native Microsoft Office Math Markup Language
//! (OMML) XML (`<m:oMath>`, `<m:oMathPara>`, `<m:f>`, `<m:rad>`, `<m:nary>`,
//! `<m:sSub>`, `<m:sSup>`, `<m:sSubSup>`, `<m:acc>`, `<m:bar>`, `<m:d>`, `<m:m>`).

use crate::ir::{ANCHOR_MATH, ANCHOR_PAR, InlineNode};
use crate::math_font_map::MathVariant;
use crate::math_noad::{CapturedMath, MathNode};
use crate::ooxml::DocumentArena;

/// Appends an inline `<m:oMath>...</m:oMath>` element to `out`.
pub fn emit_inline_omml(out: &mut String, math: &CapturedMath, arena: Option<&DocumentArena>) {
    out.push_str("<m:oMath>");
    emit_nodes(out, &math.nodes, false, arena);
    out.push_str("</m:oMath>");
}

/// Appends a display `<w:p>` containing `<m:oMathPara>` (and optional right-aligned
/// equation number when `math.eqno` is present).
pub fn emit_display_omml_paragraph(
    out: &mut String,
    math: &CapturedMath,
    two_column: bool,
    arena: Option<&DocumentArena>,
) {
    if let Some(ref eqno) = math.eqno {
        out.push_str("<w:tbl><w:tblPr><w:tblW w:w=\"5000\" w:type=\"pct\"/><w:tblCellMar><w:top w:w=\"0\" w:type=\"dxa\"/><w:left w:w=\"0\" w:type=\"dxa\"/><w:bottom w:w=\"0\" w:type=\"dxa\"/><w:right w:w=\"0\" w:type=\"dxa\"/></w:tblCellMar><w:tblBorders>");
        out.push_str("<w:top w:val=\"none\"/><w:left w:val=\"none\"/><w:bottom w:val=\"none\"/>");
        out.push_str("<w:right w:val=\"none\"/><w:insideH w:val=\"none\"/><w:insideV w:val=\"none\"/>");
        out.push_str("</w:tblBorders></w:tblPr>");
        if two_column {
            // Maximize horizontal space inside narrow 2-column width (88% math | 12% eqno)
            out.push_str("<w:tblGrid><w:gridCol w:w=\"3960\"/><w:gridCol w:w=\"540\"/></w:tblGrid>");
            out.push_str("<w:tr>");
            out.push_str("<w:tc><w:tcPr><w:tcW w:w=\"4400\" w:type=\"pct\"/><w:vAlign w:val=\"center\"/></w:tcPr>");
            out.push_str("<w:p><w:pPr><w:jc w:val=\"center\"/><w:spacing w:before=\"50\" w:after=\"50\"/></w:pPr>");
            out.push_str("<m:oMathPara><m:oMath>");
            emit_nodes(out, &math.nodes, true, arena);
            out.push_str("</m:oMath></m:oMathPara></w:p></w:tc>");
            out.push_str("<w:tc><w:tcPr><w:tcW w:w=\"600\" w:type=\"pct\"/><w:vAlign w:val=\"center\"/></w:tcPr>");
            out.push_str("<w:p><w:pPr><w:jc w:val=\"right\"/><w:spacing w:before=\"50\" w:after=\"50\"/></w:pPr>");
            out.push_str("<w:r><w:t xml:space=\"preserve\">");
            push_xml_escaped(out, eqno);
            out.push_str("</w:t></w:r></w:p></w:tc>");
            out.push_str("</w:tr></w:tbl>");
        } else {
            out.push_str("<w:tblGrid><w:gridCol w:w=\"1000\"/><w:gridCol w:w=\"7026\"/><w:gridCol w:w=\"1000\"/></w:tblGrid>");
            out.push_str("<w:tr>");
            out.push_str("<w:tc><w:tcPr><w:tcW w:w=\"550\" w:type=\"pct\"/></w:tcPr><w:p/></w:tc>");
            out.push_str("<w:tc><w:tcPr><w:tcW w:w=\"3900\" w:type=\"pct\"/><w:vAlign w:val=\"center\"/></w:tcPr>");
            out.push_str("<w:p><w:pPr><w:jc w:val=\"center\"/><w:spacing w:before=\"70\" w:after=\"70\"/></w:pPr>");
            out.push_str("<m:oMathPara><m:oMath>");
            emit_nodes(out, &math.nodes, true, arena);
            out.push_str("</m:oMath></m:oMathPara></w:p></w:tc>");
            out.push_str("<w:tc><w:tcPr><w:tcW w:w=\"550\" w:type=\"pct\"/><w:vAlign w:val=\"center\"/></w:tcPr>");
            out.push_str("<w:p><w:pPr><w:jc w:val=\"right\"/><w:spacing w:before=\"70\" w:after=\"70\"/></w:pPr>");
            out.push_str("<w:r><w:t xml:space=\"preserve\">");
            push_xml_escaped(out, eqno);
            out.push_str("</w:t></w:r></w:p></w:tc>");
            out.push_str("</w:tr></w:tbl>");
        }
    } else {
        out.push_str("<w:p><w:pPr><w:jc w:val=\"center\"/><w:spacing w:before=\"80\" w:after=\"80\"/></w:pPr>");
        out.push_str("<m:oMathPara><m:oMath>");
        emit_nodes(out, &math.nodes, true, arena);
        out.push_str("</m:oMath></m:oMathPara></w:p>");
    }
}

/// Emits an OMML equation array (`<m:eqArr>`) for multi-row `amsmath` `align` / `gather`
/// environments.
pub fn emit_eqarr_paragraph(
    out: &mut String,
    rows: &[Vec<&CapturedMath>],
    arena: Option<&DocumentArena>,
) {
    out.push_str("<w:p><w:pPr><w:jc w:val=\"center\"/><w:spacing w:before=\"100\" w:after=\"100\"/></w:pPr>");
    out.push_str("<m:oMathPara><m:oMath><m:eqArr>");
    for row in rows {
        out.push_str("<m:e>");
        for (idx, cell) in row.iter().enumerate() {
            if idx > 0 {
                emit_math_run(out, " ", MathVariant::Plain);
            }
            emit_nodes(out, &cell.nodes, true, arena);
        }
        out.push_str("</m:e>");
    }
    out.push_str("</m:eqArr></m:oMath></m:oMathPara></w:p>");
}

fn emit_nodes(
    out: &mut String,
    nodes: &[MathNode],
    is_display: bool,
    arena: Option<&DocumentArena>,
) {
    emit_nodes_rec(out, nodes, is_display, arena, 0);
}

fn emit_nodes_rec(
    out: &mut String,
    nodes: &[MathNode],
    is_display: bool,
    arena: Option<&DocumentArena>,
    ref_depth: u8,
) {
    if ref_depth > 8 {
        return;
    }
    let mut i = 0;
    while i < nodes.len() {
        // Fuse TeX `\not` (cmsy 0x36 = "̸" or "/") + relation symbol into canonical Unicode
        // negated relation (≠, ∉, ⊄, ⊈, ≢, ≁, ≉, ≮, ≯, ≰, ≱).
        if i + 1 < nodes.len()
            && let MathNode::Symbol { text: ref neg, .. } = nodes[i]
            && neg == "\u{0338}"
            && let MathNode::Symbol { text: ref rel, .. } = nodes[i + 1]
            && let Some(fused) = fuse_not_relation(rel)
        {
            emit_math_run(out, fused, MathVariant::Plain);
            i += 2;
            continue;
        }
        // Check for n-ary operator with optional scripts followed by integrand/summand
        if let Some(consumed) = try_emit_nary(out, &nodes[i..], is_display, arena) {
            i += consumed;
            continue;
        }
        if let MathNode::MathRef(mid) = &nodes[i] {
            if let Some(ar) = arena
                && let Some(nested) = ar.maths.get(mid)
            {
                emit_nodes_rec(out, &nested.nodes, is_display, arena, ref_depth + 1);
            }
        } else {
            emit_node(out, &nodes[i], is_display, arena);
        }
        i += 1;
    }
}

fn fuse_not_relation(rel: &str) -> Option<&'static str> {
    match rel {
        "=" => Some("≠"),
        "∈" => Some("∉"),
        "∋" => Some("∌"),
        "⊂" => Some("⊄"),
        "⊃" => Some("⊅"),
        "⊆" => Some("⊈"),
        "⊇" => Some("⊉"),
        "≡" => Some("≢"),
        "∼" => Some("≁"),
        "≈" => Some("≉"),
        "≃" => Some("≄"),
        "≅" => Some("≇"),
        "<" => Some("≮"),
        ">" => Some("≯"),
        "≤" => Some("≰"),
        "≥" => Some("≱"),
        "∣" | "|" => Some("∤"),
        "∥" => Some("∦"),
        _ => None,
    }
}

fn try_emit_nary(
    out: &mut String,
    slice: &[MathNode],
    is_display: bool,
    arena: Option<&DocumentArena>,
) -> Option<usize> {
    let (op_text, sub, sup, limits_mode) = match &slice[0] {
        MathNode::Symbol {
            text,
            is_large_op: true,
            limits_mode,
            ..
        } => (text.as_str(), None, None, *limits_mode),
        MathNode::Scripts { base, sub, sup } => match base.as_ref() {
            MathNode::Symbol {
                text,
                is_large_op: true,
                limits_mode,
                ..
            } => (
                text.as_str(),
                sub.as_deref(),
                sup.as_deref(),
                *limits_mode,
            ),
            _ => return None,
        },
        _ => return None,
    };

    let lim_loc = match limits_mode {
        1 => "undOvr",
        2 => "subSup",
        _ => {
            if is_display && op_text != "∫" && op_text != "∮" {
                "undOvr"
            } else {
                "subSup"
            }
        }
    };

    out.push_str("<m:nary><m:naryPr><m:chr m:val=\"");
    push_xml_escaped(out, op_text);
    out.push_str("\"/><m:limLoc m:val=\"");
    out.push_str(lim_loc);
    out.push_str("\"/>");
    if sub.is_none() {
        out.push_str("<m:subHide m:val=\"1\"/>");
    }
    if sup.is_none() {
        out.push_str("<m:supHide m:val=\"1\"/>");
    }
    out.push_str("</m:naryPr>");
    out.push_str("<m:sub>");
    if let Some(s) = sub {
        emit_nodes(out, s, false, arena);
    }
    out.push_str("</m:sub><m:sup>");
    if let Some(s) = sup {
        emit_nodes(out, s, false, arena);
    }
    out.push_str("</m:sup><m:e>");
    // Attach immediate single operand if available; otherwise keep empty body
    // so subsequent terms render cleanly after the operator.
    if slice.len() > 1 && !matches!(slice[1], MathNode::Symbol { is_large_op: true, .. }) {
        emit_node(out, &slice[1], is_display, arena);
        out.push_str("</m:e></m:nary>");
        return Some(2);
    }
    out.push_str("</m:e></m:nary>");
    Some(1)
}

fn emit_node(
    out: &mut String,
    node: &MathNode,
    is_display: bool,
    arena: Option<&DocumentArena>,
) {
    match node {
        MathNode::Symbol { text, variant, .. } => {
            emit_math_run(out, text, *variant);
        }
        MathNode::Text(text) => {
            emit_normal_math_text(out, text);
        }
        MathNode::Group(children) => {
            emit_nodes(out, children, is_display, arena);
        }
        MathNode::Scripts { base, sub, sup } => match (sub, sup) {
            (Some(sb), Some(sp)) => {
                out.push_str("<m:sSubSup><m:e>");
                emit_node(out, base, is_display, arena);
                out.push_str("</m:e><m:sub>");
                emit_nodes(out, sb, false, arena);
                out.push_str("</m:sub><m:sup>");
                emit_nodes(out, sp, false, arena);
                out.push_str("</m:sup></m:sSubSup>");
            }
            (Some(sb), None) => {
                out.push_str("<m:sSub><m:e>");
                emit_node(out, base, is_display, arena);
                out.push_str("</m:e><m:sub>");
                emit_nodes(out, sb, false, arena);
                out.push_str("</m:sub></m:sSub>");
            }
            (None, Some(sp)) => {
                out.push_str("<m:sSup><m:e>");
                emit_node(out, base, is_display, arena);
                out.push_str("</m:e><m:sup>");
                emit_nodes(out, sp, false, arena);
                out.push_str("</m:sup></m:sSup>");
            }
            (None, None) => emit_node(out, base, is_display, arena),
        },
        MathNode::Fraction {
            num,
            den,
            no_bar,
            left_delim,
            right_delim,
        } => {
            let has_delims = left_delim.is_some() || right_delim.is_some();
            if has_delims {
                emit_delim_open(out, left_delim.as_deref(), right_delim.as_deref());
            }
            out.push_str("<m:f>");
            if *no_bar {
                out.push_str("<m:fPr><m:type m:val=\"noBar\"/></m:fPr>");
            }
            out.push_str("<m:num>");
            emit_nodes(out, num, false, arena);
            out.push_str("</m:num><m:den>");
            emit_nodes(out, den, false, arena);
            out.push_str("</m:den></m:f>");
            if has_delims {
                out.push_str("</m:e></m:d>");
            }
        }
        MathNode::Radical { radicand, degree } => {
            out.push_str("<m:rad>");
            if degree.is_none() {
                out.push_str("<m:radPr><m:degHide m:val=\"1\"/></m:radPr>");
            }
            out.push_str("<m:deg>");
            if let Some(d) = degree {
                emit_nodes(out, d, false, arena);
            }
            out.push_str("</m:deg><m:e>");
            emit_nodes(out, radicand, false, arena);
            out.push_str("</m:e></m:rad>");
        }
        MathNode::Accent { accent_char, base } => {
            out.push_str("<m:acc><m:accPr><m:chr m:val=\"");
            push_xml_escaped(out, accent_char);
            out.push_str("\"/></m:accPr><m:e>");
            emit_nodes(out, base, false, arena);
            out.push_str("</m:e></m:acc>");
        }
        MathNode::Bar { base, is_over } => {
            out.push_str("<m:bar><m:barPr><m:pos m:val=\"");
            out.push_str(if *is_over { "top" } else { "bot" });
            out.push_str("\"/></m:barPr><m:e>");
            emit_nodes(out, base, false, arena);
            out.push_str("</m:e></m:bar>");
        }
        MathNode::Delimiter { left, right, body } => {
            emit_delim_open(out, left.as_deref(), right.as_deref());
            emit_nodes(out, body, is_display, arena);
            out.push_str("</m:e></m:d>");
        }
        MathNode::Matrix { rows } => {
            out.push_str("<m:m>");
            for row in rows {
                out.push_str("<m:mr>");
                for cell in row {
                    out.push_str("<m:e>");
                    emit_nodes(out, cell, false, arena);
                    out.push_str("</m:e>");
                }
                out.push_str("</m:mr>");
            }
            out.push_str("</m:m>");
        }
        MathNode::TableRef(tbl_id) => {
            if let Some(ar) = arena {
                emit_table_ref_omml(out, *tbl_id, ar);
            }
        }
        MathNode::MathRef(mid) => {
            if let Some(ar) = arena
                && let Some(nested) = ar.maths.get(mid)
            {
                emit_nodes_rec(out, &nested.nodes, is_display, arena, 1);
            }
        }
    }
}

fn emit_table_ref_omml(out: &mut String, tbl_id: u32, arena: &DocumentArena) {
    let Some(tbl) = arena.tables.get(&tbl_id) else {
        return;
    };
    let env_low = tbl.env_name.to_ascii_lowercase();
    let is_eqarr = matches!(
        env_low.as_str(),
        "aligned" | "alignedat" | "split" | "gathered" | "align" | "align*" | "gather" | "gather*" | "eqnarray" | "eqnarray*" | "equation" | "equation*"
    );

    if is_eqarr {
        out.push_str("<m:eqArr>");
        for row in &tbl.rows {
            let mut has_content = false;
            let mut row_xml = String::new();
            for cell in &row.cells {
                emit_math_cell_inlines(&mut row_xml, &cell.block_handles, arena, &mut has_content);
            }
            if has_content {
                out.push_str("<m:e>");
                out.push_str(&row_xml);
                out.push_str("</m:e>");
            }
        }
        out.push_str("</m:eqArr>");
    } else {
        out.push_str("<m:m>");
        for row in &tbl.rows {
            out.push_str("<m:mr>");
            for cell in &row.cells {
                out.push_str("<m:e>");
                let mut has_content = false;
                emit_math_cell_inlines(out, &cell.block_handles, arena, &mut has_content);
                out.push_str("</m:e>");
            }
            out.push_str("</m:mr>");
        }
        out.push_str("</m:m>");
    }
}

fn emit_math_cell_inlines(
    out: &mut String,
    handles: &[(u8, u32)],
    arena: &DocumentArena,
    has_content: &mut bool,
) {
    for &(kind, hid) in handles {
        if kind == ANCHOR_MATH
            && let Some(m) = arena.maths.get(&hid)
            && !m.nodes.is_empty()
        {
            *has_content = true;
            emit_nodes(out, &m.nodes, true, Some(arena));
        } else if kind == ANCHOR_PAR
            && let Some(par) = arena.paragraphs.get(&hid)
        {
            for inl in &par.inlines {
                match inl {
                    InlineNode::Math { math_id, .. } => {
                        if let Some(m) = arena.maths.get(math_id)
                            && !m.nodes.is_empty()
                        {
                            *has_content = true;
                            emit_nodes(out, &m.nodes, true, Some(arena));
                        }
                    }
                    InlineNode::Text { text, .. } => {
                        let t = text.trim();
                        if !t.is_empty() {
                            *has_content = true;
                            emit_normal_math_text(out, text.as_str());
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

fn emit_delim_open(out: &mut String, left: Option<&str>, right: Option<&str>) {
    out.push_str("<m:d><m:dPr>");
    out.push_str("<m:begChr m:val=\"");
    if let Some(l) = left {
        push_xml_escaped(out, l);
    }
    out.push_str("\"/><m:endChr m:val=\"");
    if let Some(r) = right {
        push_xml_escaped(out, r);
    }
    out.push_str("\"/></m:dPr><m:e>");
}

fn emit_math_run(out: &mut String, text: &str, variant: MathVariant) {
    if text.is_empty() {
        return;
    }
    out.push_str("<m:r>");
    match variant {
        MathVariant::Default => {}
        MathVariant::Plain => {
            out.push_str("<m:rPr><m:sty m:val=\"p\"/></m:rPr>");
        }
        MathVariant::Bold => {
            out.push_str("<m:rPr><m:sty m:val=\"b\"/></m:rPr>");
        }
        MathVariant::Italic => {
            out.push_str("<m:rPr><m:sty m:val=\"i\"/></m:rPr>");
        }
        MathVariant::BoldItalic => {
            out.push_str("<m:rPr><m:sty m:val=\"bi\"/></m:rPr>");
        }
        MathVariant::DoubleStruck => {
            out.push_str("<m:rPr><m:scr m:val=\"double-struck\"/><m:sty m:val=\"p\"/></m:rPr>");
        }
        MathVariant::Script => {
            out.push_str("<m:rPr><m:scr m:val=\"script\"/><m:sty m:val=\"p\"/></m:rPr>");
        }
        MathVariant::Fraktur => {
            out.push_str("<m:rPr><m:scr m:val=\"fraktur\"/><m:sty m:val=\"p\"/></m:rPr>");
        }
        MathVariant::SansSerif => {
            out.push_str("<m:rPr><m:scr m:val=\"sans-serif\"/><m:sty m:val=\"p\"/></m:rPr>");
        }
        MathVariant::Monospace => {
            out.push_str("<m:rPr><m:scr m:val=\"monospace\"/><m:sty m:val=\"p\"/></m:rPr>");
        }
    }
    out.push_str("<m:t xml:space=\"preserve\">");
    push_xml_escaped(out, text);
    out.push_str("</m:t></m:r>");
}

fn emit_normal_math_text(out: &mut String, text: &str) {
    if text.is_empty() {
        return;
    }
    out.push_str("<m:r><m:rPr><m:nor/></m:rPr><w:rPr><w:rFonts w:ascii=\"Times New Roman\" w:hAnsi=\"Times New Roman\" w:eastAsia=\"SimSun\"/></w:rPr><m:t xml:space=\"preserve\">");
    push_xml_escaped(out, text);
    out.push_str("</m:t></m:r>");
}

pub fn push_xml_escaped(out: &mut String, s: &str) {
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math_noad::*;

    #[test]
    fn emits_fraction_superscript_nary_and_cjk_text_omml() {
        let mut b = MathTreeBuilder::new(1, false);
        // \text{准确率} = \frac{a^2}{b} + \sum_{i=1}^{n} x_i
        b.push_op(MATH_OP_TEXT, 0, 0, "准确率");
        b.push_op(MATH_OP_SYMBOL, b'=' as u32, 19 << 8, "cmr10");
        b.push_op(MATH_OP_FRAC_START, 65536, 0, "");
        b.push_op(MATH_OP_SYMBOL, b'a' as u32, (16 << 8) | 1, "cmmi10");
        b.push_op(MATH_OP_SUP_START, 0, 0, "");
        b.push_op(MATH_OP_SYMBOL, b'2' as u32, 16 << 8, "cmr10");
        b.push_op(MATH_OP_SUP_END, 0, 0, "");
        b.push_op(MATH_OP_FRAC_DEN, 0, 0, "");
        b.push_op(MATH_OP_SYMBOL, b'b' as u32, (16 << 8) | 1, "cmmi10");
        b.push_op(MATH_OP_FRAC_END, 0, 0, "");
        b.push_op(MATH_OP_SYMBOL, 0x50, (17 << 8) | 3, "cmex10");
        b.push_op(MATH_OP_SUB_START, 0, 0, "");
        b.push_op(MATH_OP_SYMBOL, b'i' as u32, (16 << 8) | 1, "cmmi10");
        b.push_op(MATH_OP_SUB_END, 0, 0, "");
        b.push_op(MATH_OP_SUP_START, 0, 0, "");
        b.push_op(MATH_OP_SYMBOL, b'n' as u32, (16 << 8) | 1, "cmmi10");
        b.push_op(MATH_OP_SUP_END, 0, 0, "");
        b.push_op(MATH_OP_SYMBOL, b'x' as u32, (16 << 8) | 1, "cmmi10");
        let math = b.finish();

        let mut xml = String::new();
        emit_inline_omml(&mut xml, &math, None);
        assert!(xml.contains("<m:oMath>"), "{xml}");
        assert!(xml.contains("准确率"), "{xml}");
        assert!(xml.contains("<m:f><m:num><m:sSup>"), "{xml}");
        assert!(xml.contains("<m:nary><m:naryPr><m:chr m:val=\"∑\"/>"), "{xml}");
    }

    #[test]
    fn expands_nested_math_ref_with_eqno() {
        let mut inner_b = MathTreeBuilder::new(10, false);
        inner_b.push_op(MATH_OP_ACCENT_START, 0x5F, 0, "cmr10");
        inner_b.push_op(MATH_OP_SYMBOL, b'Q' as u32, (16 << 8) | 1, "cmmi10");
        inner_b.push_op(MATH_OP_ACCENT_END, 0, 0, "");
        inner_b.push_op(MATH_OP_SYMBOL, b'=' as u32, 19 << 8, "cmr10");
        inner_b.push_op(MATH_OP_SYMBOL, b'L' as u32, (16 << 8) | 1, "cmmi10");
        let inner = inner_b.finish();

        let mut outer_b = MathTreeBuilder::new(11, true);
        outer_b.push_op(MATH_OP_MATH_REF, 10, 0, "");
        outer_b.push_op(MATH_OP_EQNO, 0, 0, "(8)");
        let outer = outer_b.finish();

        let mut arena = DocumentArena::default();
        arena.maths.insert(10, inner);
        arena.maths.insert(11, outer.clone());

        let mut xml = String::new();
        emit_display_omml_paragraph(&mut xml, &outer, true, Some(&arena));
        assert!(xml.contains("<m:acc>"), "{xml}");
        assert!(xml.contains("(8)"), "{xml}");
        assert!(xml.contains("<w:tbl>"), "{xml}");
    }
}
