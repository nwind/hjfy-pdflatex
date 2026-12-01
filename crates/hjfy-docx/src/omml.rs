//! Translates `MathNode` ASTs into native Microsoft Office Math Markup Language
//! (OMML) XML (`<m:oMath>`, `<m:oMathPara>`, `<m:f>`, `<m:rad>`, `<m:nary>`,
//! `<m:sSub>`, `<m:sSup>`, `<m:sSubSup>`, `<m:acc>`, `<m:bar>`, `<m:d>`, `<m:m>`).

use crate::ir::{ANCHOR_MATH, ANCHOR_PAR, ANCHOR_TABLE_START, InlineNode};
use crate::math_font_map::MathVariant;
use crate::math_noad::{CapturedMath, MathNode};
use crate::ooxml::DocumentArena;

/// Appends an inline `<m:oMath>...</m:oMath>` element to `out` (omitted if empty).
pub fn emit_inline_omml(out: &mut String, math: &CapturedMath, arena: Option<&DocumentArena>) {
    let mut inner = String::new();
    emit_nodes(&mut inner, &math.nodes, false, arena);
    if !inner.is_empty() {
        out.push_str("<m:oMath>");
        out.push_str(&inner);
        out.push_str("</m:oMath>");
    }
}

/// Appends a display `<w:p>` containing `<m:oMathPara>` (and optional right-aligned
/// equation number when `math.eqno` is present).
pub fn emit_display_omml_paragraph(
    out: &mut String,
    math: &CapturedMath,
    two_column: bool,
    arena: Option<&DocumentArena>,
) {
    // Unwrap outer amsmath `\begin{equation}\begin{split}...\end{split}\end{equation}` wrapper
    // table: a 1-row table whose cells contain a nested inner alignment table + an equation tag "(3)".
    let mut unwrapped_nodes: Option<Vec<MathNode>> = None;
    let mut unwrapped_eqno: Option<String> = None;
    if math.eqno.is_none()
        && math.nodes.len() == 1
        && let MathNode::TableRef(outer_tbl_id) = math.nodes[0]
        && let Some(ar) = arena
        && let Some((inner_tbl_id, eqno)) = unwrap_outer_eq_table(outer_tbl_id, ar)
    {
        unwrapped_nodes = Some(vec![MathNode::TableRef(inner_tbl_id)]);
        unwrapped_eqno = Some(eqno);
    }
    let effective_nodes: &[MathNode] = unwrapped_nodes.as_deref().unwrap_or(&math.nodes);
    let effective_eqno: Option<&str> = unwrapped_eqno.as_deref().or(math.eqno.as_deref());
    // Pure long prose inside `\begin{equation}\boxed{\parbox{...}{...}}\end{equation}`:
    // OMML `<m:oMath>` cannot wrap a single long `<m:t>` inside a table cell (Word clips it
    // and crushes the right eqno cell). Emit as wrappable Word text inside the centered cell.
    let pure_long_prose = extract_pure_long_prose_equation(effective_nodes, arena);

    if let Some(eqno) = effective_eqno {
        out.push_str("<w:tbl><w:tblPr><w:tblW w:w=\"5000\" w:type=\"pct\"/><w:tblCellMar><w:top w:w=\"0\" w:type=\"dxa\"/><w:left w:w=\"0\" w:type=\"dxa\"/><w:bottom w:w=\"0\" w:type=\"dxa\"/><w:right w:w=\"0\" w:type=\"dxa\"/></w:tblCellMar><w:tblBorders>");
        out.push_str("<w:top w:val=\"none\"/><w:left w:val=\"none\"/><w:bottom w:val=\"none\"/>");
        out.push_str("<w:right w:val=\"none\"/><w:insideH w:val=\"none\"/><w:insideV w:val=\"none\"/>");
        out.push_str("</w:tblBorders></w:tblPr>");
        if two_column {
            // Allocate enough width for right eqno so tags like `(22)` or `(A.12)` never wrap.
            let eqno_pct = (eqno.chars().count() * 140 + 280).clamp(850, 1200);
            let math_pct = 5000 - eqno_pct;
            let eqno_col = (4500 * eqno_pct) / 5000;
            let math_col = 4500 - eqno_col;
            out.push_str("<w:tblGrid><w:gridCol w:w=\"");
            out.push_str(&math_col.to_string());
            out.push_str("\"/><w:gridCol w:w=\"");
            out.push_str(&eqno_col.to_string());
            out.push_str("\"/></w:tblGrid>");
            out.push_str("<w:tr>");
            out.push_str("<w:tc><w:tcPr><w:tcW w:w=\"");
            out.push_str(&math_pct.to_string());
            out.push_str("\" w:type=\"pct\"/><w:vAlign w:val=\"center\"/></w:tcPr>");
            out.push_str("<w:p><w:pPr><w:jc w:val=\"center\"/><w:spacing w:before=\"50\" w:after=\"50\"/></w:pPr>");
            if let Some(ref prose) = pure_long_prose {
                out.push_str("<w:r><w:rPr><w:i/></w:rPr><w:t xml:space=\"preserve\">");
                push_xml_escaped(out, prose);
                out.push_str("</w:t></w:r></w:p></w:tc>");
            } else {
                out.push_str("<m:oMathPara><m:oMath>");
                emit_nodes(out, effective_nodes, true, arena);
                out.push_str("</m:oMath></m:oMathPara></w:p></w:tc>");
            }
            out.push_str("<w:tc><w:tcPr><w:tcW w:w=\"");
            out.push_str(&eqno_pct.to_string());
            out.push_str("\" w:type=\"pct\"/><w:noWrap/><w:vAlign w:val=\"center\"/></w:tcPr>");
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
            if let Some(ref prose) = pure_long_prose {
                out.push_str("<w:r><w:rPr><w:i/></w:rPr><w:t xml:space=\"preserve\">");
                push_xml_escaped(out, prose);
                out.push_str("</w:t></w:r></w:p></w:tc>");
            } else {
                out.push_str("<m:oMathPara><m:oMath>");
                emit_nodes(out, effective_nodes, true, arena);
                out.push_str("</m:oMath></m:oMathPara></w:p></w:tc>");
            }
            out.push_str("<w:tc><w:tcPr><w:tcW w:w=\"550\" w:type=\"pct\"/><w:noWrap/><w:vAlign w:val=\"center\"/></w:tcPr>");
            out.push_str("<w:p><w:pPr><w:jc w:val=\"right\"/><w:spacing w:before=\"70\" w:after=\"70\"/></w:pPr>");
            out.push_str("<w:r><w:t xml:space=\"preserve\">");
            push_xml_escaped(out, eqno);
            out.push_str("</w:t></w:r></w:p></w:tc>");
            out.push_str("</w:tr></w:tbl>");
        }
    } else if let Some(ref prose) = pure_long_prose {
        out.push_str("<w:p><w:pPr><w:jc w:val=\"center\"/><w:spacing w:before=\"80\" w:after=\"80\"/></w:pPr><w:r><w:rPr><w:i/></w:rPr><w:t xml:space=\"preserve\">");
        push_xml_escaped(out, prose);
        out.push_str("</w:t></w:r></w:p>");
    } else {
        let mut math_buf = String::new();
        emit_nodes(&mut math_buf, effective_nodes, true, arena);
        if math_buf.is_empty() {
            return;
        }
        out.push_str("<w:p><w:pPr><w:jc w:val=\"center\"/><w:spacing w:before=\"80\" w:after=\"80\"/></w:pPr>");
        out.push_str("<m:oMathPara><m:oMath>");
        out.push_str(&math_buf);
        out.push_str("</m:oMath></m:oMathPara></w:p>");
    }
}

fn extract_pure_long_prose_equation(
    nodes: &[MathNode],
    arena: Option<&DocumentArena>,
) -> Option<String> {
    fn collect(
        nodes: &[MathNode],
        arena: Option<&DocumentArena>,
        buf: &mut String,
        depth: u8,
    ) -> bool {
        if depth > 6 {
            return false;
        }
        for n in nodes {
            match n {
                MathNode::Text(t) => {
                    if !buf.is_empty() && !buf.ends_with(' ') && !t.starts_with(' ') {
                        buf.push(' ');
                    }
                    buf.push_str(t);
                }
                MathNode::Group(ch) => {
                    if !collect(ch, arena, buf, depth + 1) {
                        return false;
                    }
                }
                MathNode::MathRef(mid) => {
                    let Some(m) = arena.and_then(|ar| ar.maths.get(mid)) else {
                        return false;
                    };
                    if !collect(&m.nodes, arena, buf, depth + 1) {
                        return false;
                    }
                }
                _ => return false,
            }
        }
        true
    }
    let mut s = String::new();
    if collect(nodes, arena, &mut s, 0) {
        let trimmed = s.trim();
        if trimmed.chars().count() >= 45 && trimmed.contains(' ') {
            return Some(trimmed.to_owned());
        }
    }
    None
}

pub(crate) fn looks_like_eqno_tag(s: &str) -> bool {
    let t = s.trim();
    if t.len() < 3 || t.len() > 24 {
        return false;
    }
    let wrapped = (t.starts_with('(') && t.ends_with(')'))
        || (t.starts_with('[') && t.ends_with(']'));
    wrapped && t.bytes().any(|b| b.is_ascii_digit())
}

pub(crate) fn unwrap_outer_eq_table(tbl_id: u32, arena: &DocumentArena) -> Option<(u32, String)> {
    let tbl = arena.tables.get(&tbl_id)?;
    if tbl.rows.len() != 1 {
        return None;
    }
    let mut inner_tbl_id: Option<u32> = None;
    let mut eqno_text: Option<String> = None;
    for cell in &tbl.rows[0].cells {
        for &(kind, hid) in &cell.block_handles {
            if kind == ANCHOR_TABLE_START && hid != tbl_id {
                if inner_tbl_id.is_some() {
                    return None;
                }
                inner_tbl_id = Some(hid);
            } else if kind == ANCHOR_PAR
                && let Some(par) = arena.paragraphs.get(&hid)
            {
                let txt = par.plain_text();
                let trimmed = txt.trim();
                if trimmed.is_empty() {
                    // Check if this cell holds a single inline math wrapping a nested table (e.g. `split` inside `equation`)
                    let mut math_tbl: Option<u32> = None;
                    let mut only_tbl_math = true;
                    for inl in &par.inlines {
                        match inl {
                            InlineNode::Math { math_id, .. } => {
                                if let Some(m) = arena.maths.get(math_id)
                                    && m.nodes.len() == 1
                                    && let MathNode::TableRef(sub_tid) = m.nodes[0]
                                    && sub_tid != tbl_id
                                    && math_tbl.is_none()
                                {
                                    math_tbl = Some(sub_tid);
                                } else {
                                    only_tbl_math = false;
                                }
                            }
                            InlineNode::Text { text, .. } if text.trim().is_empty() => {}
                            _ => {
                                only_tbl_math = false;
                            }
                        }
                    }
                    if only_tbl_math
                        && let Some(sub_tid) = math_tbl
                    {
                        if inner_tbl_id.is_some() {
                            return None;
                        }
                        inner_tbl_id = Some(sub_tid);
                    }
                    continue;
                }
                if looks_like_eqno_tag(trimmed) && eqno_text.is_none() {
                    eqno_text = Some(trimmed.to_owned());
                } else {
                    return None;
                }
            } else if kind == ANCHOR_MATH {
                return None;
            }
        }
    }
    Some((inner_tbl_id?, eqno_text?))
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

/// Emits a borderless 2-col (in narrow column) or 3-col (full width) Word table for
/// numbered `amsmath` `align` / `gather` / `eqnarray` blocks so each numbered row keeps
/// its exact flush-right equation number `(2.1)`, `(19)`, etc.
pub fn emit_numbered_eqarr_table(
    out: &mut String,
    rows: &[(Vec<&CapturedMath>, Option<&str>)],
    two_column: bool,
    arena: Option<&DocumentArena>,
) {
    if rows.is_empty() {
        return;
    }
    let max_eqno_chars = rows
        .iter()
        .filter_map(|(_, eq)| eq.map(|s| s.chars().count()))
        .max()
        .unwrap_or(3);
    out.push_str("<w:tbl><w:tblPr><w:tblW w:w=\"5000\" w:type=\"pct\"/><w:tblCellMar><w:top w:w=\"0\" w:type=\"dxa\"/><w:left w:w=\"0\" w:type=\"dxa\"/><w:bottom w:w=\"0\" w:type=\"dxa\"/><w:right w:w=\"0\" w:type=\"dxa\"/></w:tblCellMar><w:tblBorders>");
    out.push_str("<w:top w:val=\"none\"/><w:left w:val=\"none\"/><w:bottom w:val=\"none\"/>");
    out.push_str("<w:right w:val=\"none\"/><w:insideH w:val=\"none\"/><w:insideV w:val=\"none\"/>");
    out.push_str("</w:tblBorders></w:tblPr>");
    let (eqno_pct, math_pct) = if two_column {
        let ep = (max_eqno_chars * 140 + 280).clamp(850, 1250);
        let mp = 5000 - ep;
        let eqno_col = (4500 * ep) / 5000;
        let math_col = 4500 - eqno_col;
        out.push_str("<w:tblGrid><w:gridCol w:w=\"");
        out.push_str(&math_col.to_string());
        out.push_str("\"/><w:gridCol w:w=\"");
        out.push_str(&eqno_col.to_string());
        out.push_str("\"/></w:tblGrid>");
        (ep, mp)
    } else {
        out.push_str("<w:tblGrid><w:gridCol w:w=\"1000\"/><w:gridCol w:w=\"7026\"/><w:gridCol w:w=\"1000\"/></w:tblGrid>");
        (550, 3900)
    };
    for (row_maths, eqno_opt) in rows {
        let mut math_buf = String::new();
        for (idx, cell) in row_maths.iter().enumerate() {
            if idx > 0 {
                emit_math_run(&mut math_buf, " ", MathVariant::Plain);
            }
            emit_nodes(&mut math_buf, &cell.nodes, true, arena);
        }
        if math_buf.is_empty() && eqno_opt.is_none() {
            continue;
        }
        out.push_str("<w:tr>");
        if !two_column {
            out.push_str("<w:tc><w:tcPr><w:tcW w:w=\"550\" w:type=\"pct\"/></w:tcPr><w:p/></w:tc>");
        }
        out.push_str("<w:tc><w:tcPr><w:tcW w:w=\"");
        out.push_str(&math_pct.to_string());
        out.push_str("\" w:type=\"pct\"/><w:vAlign w:val=\"center\"/></w:tcPr>");
        if math_buf.is_empty() {
            out.push_str("<w:p/>");
        } else {
            out.push_str("<w:p><w:pPr><w:jc w:val=\"center\"/><w:spacing w:before=\"50\" w:after=\"50\"/></w:pPr>");
            out.push_str("<m:oMathPara><m:oMath>");
            out.push_str(&math_buf);
            out.push_str("</m:oMath></m:oMathPara></w:p>");
        }
        out.push_str("</w:tc>");
        out.push_str("<w:tc><w:tcPr><w:tcW w:w=\"");
        out.push_str(&eqno_pct.to_string());
        out.push_str("\" w:type=\"pct\"/><w:noWrap/><w:vAlign w:val=\"center\"/></w:tcPr>");
        if let Some(eqno) = eqno_opt {
            out.push_str("<w:p><w:pPr><w:jc w:val=\"right\"/><w:spacing w:before=\"50\" w:after=\"50\"/></w:pPr>");
            out.push_str("<w:r><w:t xml:space=\"preserve\">");
            push_xml_escaped(out, eqno);
            out.push_str("</w:t></w:r></w:p>");
        } else {
            out.push_str("<w:p/>");
        }
        out.push_str("</w:tc></w:tr>");
    }
    out.push_str("</w:tbl>");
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
        // Fuse TeX `\not` (cmsy 0x36 = "̸") or `\c@ncel` (`/` in `\notin`) + relation symbol
        // into canonical Unicode negated relation (unwrapping single-symbol Group/MathRef).
        if i + 1 < nodes.len()
            && let Some(neg) = single_symbol_text(&nodes[i], arena, 0)
            && (neg == "\u{0338}" || neg == "/")
            && let Some(rel) = single_symbol_text(&nodes[i + 1], arena, 0)
            && let Some(fused) = fuse_not_relation(rel, neg == "\u{0338}")
        {
            emit_math_run(out, fused, MathVariant::Plain);
            i += 2;
            continue;
        }
        // Fuse TeX `\mapstochar` (cmsy 0x37 sentinel) + arrow into ↦ / ↤ / ⟼ / ⤇.
        if let Some(ch) = single_symbol_text(&nodes[i], arena, 0)
            && ch == "\u{E037}"
        {
            if i + 2 < nodes.len()
                && let Some(mid) = single_symbol_text(&nodes[i + 1], arena, 0)
                && matches!(mid, "−" | "-")
                && let Some(arr) = single_symbol_text(&nodes[i + 2], arena, 0)
                && arr == "→"
            {
                emit_math_run(out, "⟼", MathVariant::Plain);
                i += 3;
                continue;
            }
            if i + 1 < nodes.len()
                && let Some(arr) = single_symbol_text(&nodes[i + 1], arena, 0)
            {
                let fused = match arr {
                    "→" => Some("↦"),
                    "←" => Some("↤"),
                    "⇒" => Some("⤇"),
                    "⇐" => Some("⤆"),
                    _ => None,
                };
                if let Some(sym) = fused {
                    emit_math_run(out, sym, MathVariant::Plain);
                    i += 2;
                    continue;
                }
            }
            emit_math_run(out, "↦", MathVariant::Plain);
            i += 1;
            continue;
        }
        // Fuse TeX `\hookrightarrow` (\lhook + →), `\hookleftarrow` (← + \rhook),
        // and long arrows (`\longrightarrow` = \relbar + →, `\Longrightarrow` = \Relbar + ⇒,
        // `\longleftrightarrow` = ← + →, `\Longleftrightarrow` = ⇐ + ⇒).
        if i + 1 < nodes.len()
            && let Some(a) = single_symbol_text(&nodes[i], arena, 0)
            && let Some(b) = single_symbol_text(&nodes[i + 1], arena, 0)
        {
            let fused = match (a, b) {
                ("↩", "→") => Some("↪"),
                ("←", "↪") => Some("↩"),
                ("−", "→") | ("-", "→") => Some("⟶"),
                ("=", "⇒") => Some("⟹"),
                ("←", "→") => Some("⟷"),
                ("⇐", "⇒") => Some("⟺"),
                _ => None,
            };
            if let Some(sym) = fused {
                emit_math_run(out, sym, MathVariant::Plain);
                i += 2;
                continue;
            }
        }
        // Fuse amsmath empty-base accent_noad (`\bar{\boldsymbol{\delta}}^{(i)}` emits
        // `Accent { base: [] }` immediately followed by `Scripts { base: δ, ... }` or target node).
        if i + 1 < nodes.len()
            && let MathNode::Accent {
                ref accent_char,
                ref base,
            } = nodes[i]
            && base.is_empty()
        {
            match &nodes[i + 1] {
                MathNode::Scripts {
                    base: sb_base,
                    sub,
                    sup,
                    limits_mode,
                } => {
                    let accented = MathNode::Scripts {
                        base: Box::new(MathNode::Accent {
                            accent_char: accent_char.clone(),
                            base: vec![(**sb_base).clone()],
                        }),
                        sub: sub.clone(),
                        sup: sup.clone(),
                        limits_mode: *limits_mode,
                    };
                    emit_node(out, &accented, is_display, arena);
                    i += 2;
                    continue;
                }
                next_node => {
                    let accented = MathNode::Accent {
                        accent_char: accent_char.clone(),
                        base: vec![next_node.clone()],
                    };
                    emit_node(out, &accented, is_display, arena);
                    i += 2;
                    continue;
                }
            }
        }
        // Join LaTeX `\sqrt[n]{x}` (`\r@@t`: raised `\rootbox` + `RadicalJoin` + `\sqrt{x}`).
        if i + 2 < nodes.len()
            && matches!(nodes[i + 1], MathNode::RadicalJoin)
            && let Some(radicand) = extract_degreeless_radicand(&nodes[i + 2], arena, 0)
        {
            out.push_str("<m:rad><m:deg>");
            emit_node(out, &nodes[i], false, arena);
            out.push_str("</m:deg><m:e>");
            emit_nodes(out, radicand, false, arena);
            out.push_str("</m:e></m:rad>");
            i += 3;
            continue;
        }
        // Pair TeX `\big`/`\Big`/`\bigg`/`\Bigg` empty `\left<d>\vbox{}\right.` delimiters
        // (including closing delimiters carrying sub/superscripts like `\Big|^\beta` or
        // `\Big)^{1/\beta}`) into native stretching OMML `<m:d>` groups.
        if let Some(open_ch) = empty_single_delim_char(&nodes[i], arena, 0)
            && let Some(expected_close) = matching_big_close_delim(open_ch)
            && let Some(close_idx) =
                find_matching_big_close(&nodes[i + 1..], open_ch, expected_close, arena)
        {
            let j = i + 1 + close_idx;
            let inner_slice = &nodes[i + 1..j];
            if let MathNode::Scripts {
                sub,
                sup,
                ..
            } = &nodes[j]
            {
                match (sub.as_deref(), sup.as_deref()) {
                    (Some(sb), Some(sp)) => {
                        out.push_str("<m:sSubSup><m:e>");
                        emit_delim_open(out, Some(open_ch), Some(expected_close));
                        emit_nodes_rec(out, inner_slice, is_display, arena, ref_depth);
                        out.push_str("</m:e></m:d></m:e><m:sub>");
                        emit_nodes(out, sb, false, arena);
                        out.push_str("</m:sub><m:sup>");
                        emit_nodes(out, sp, false, arena);
                        out.push_str("</m:sup></m:sSubSup>");
                    }
                    (Some(sb), None) => {
                        out.push_str("<m:sSub><m:e>");
                        emit_delim_open(out, Some(open_ch), Some(expected_close));
                        emit_nodes_rec(out, inner_slice, is_display, arena, ref_depth);
                        out.push_str("</m:e></m:d></m:e><m:sub>");
                        emit_nodes(out, sb, false, arena);
                        out.push_str("</m:sub></m:sSub>");
                    }
                    (None, Some(sp)) => {
                        out.push_str("<m:sSup><m:e>");
                        emit_delim_open(out, Some(open_ch), Some(expected_close));
                        emit_nodes_rec(out, inner_slice, is_display, arena, ref_depth);
                        out.push_str("</m:e></m:d></m:e><m:sup>");
                        emit_nodes(out, sp, false, arena);
                        out.push_str("</m:sup></m:sSup>");
                    }
                    (None, None) => {
                        emit_delim_open(out, Some(open_ch), Some(expected_close));
                        emit_nodes_rec(out, inner_slice, is_display, arena, ref_depth);
                        out.push_str("</m:e></m:d>");
                    }
                }
            } else {
                emit_delim_open(out, Some(open_ch), Some(expected_close));
                emit_nodes_rec(out, inner_slice, is_display, arena, ref_depth);
                out.push_str("</m:e></m:d>");
            }
            i = j + 1;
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

fn single_symbol_text<'a>(
    node: &'a MathNode,
    arena: Option<&'a DocumentArena>,
    depth: u8,
) -> Option<&'a str> {
    if depth > 4 {
        return None;
    }
    match node {
        MathNode::Symbol { text, .. } => Some(text.as_str()),
        MathNode::Group(children) if children.len() == 1 => {
            single_symbol_text(&children[0], arena, depth + 1)
        }
        MathNode::MathRef(mid) => {
            let m = arena?.maths.get(mid)?;
            if m.nodes.len() == 1 {
                single_symbol_text(&m.nodes[0], arena, depth + 1)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn fuse_not_relation(rel: &str, allow_pipe: bool) -> Option<&'static str> {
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
        "≍" => Some("≭"),
        "<" => Some("≮"),
        ">" => Some("≯"),
        "≤" | "⩽" => Some("≰"),
        "≥" | "⩾" => Some("≱"),
        "≺" => Some("⊀"),
        "≻" => Some("⊁"),
        "≼" => Some("⋠"),
        "≽" => Some("⋡"),
        "∣" => Some("∤"),
        "|" if allow_pipe => Some("∤"),
        "∥" => Some("∦"),
        "⊢" => Some("⊬"),
        "⊨" => Some("⊭"),
        "∃" => Some("∄"),
        "→" => Some("↛"),
        "←" => Some("↚"),
        "↔" => Some("↮"),
        "⇒" => Some("⇏"),
        "⇐" => Some("⇍"),
        "⇔" => Some("⇎"),
        _ => None,
    }
}

fn extract_degreeless_radicand<'a>(
    node: &'a MathNode,
    arena: Option<&'a DocumentArena>,
    depth: u8,
) -> Option<&'a [MathNode]> {
    if depth > 4 {
        return None;
    }
    match node {
        MathNode::Radical {
            radicand,
            degree: None,
        } => Some(radicand.as_slice()),
        MathNode::Group(children) if children.len() == 1 => {
            extract_degreeless_radicand(&children[0], arena, depth + 1)
        }
        MathNode::MathRef(mid) => {
            let m = arena?.maths.get(mid)?;
            if m.nodes.len() == 1 {
                extract_degreeless_radicand(&m.nodes[0], arena, depth + 1)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn empty_single_delim_char<'a>(
    node: &'a MathNode,
    arena: Option<&'a DocumentArena>,
    depth: u8,
) -> Option<&'a str> {
    if depth > 4 {
        return None;
    }
    match node {
        MathNode::Delimiter { left, right, body } if body.is_empty() => match (left, right) {
            (Some(l), None) if !l.is_empty() => Some(l.as_str()),
            (None, Some(r)) if !r.is_empty() => Some(r.as_str()),
            _ => None,
        },
        MathNode::Group(children) if children.len() == 1 => {
            empty_single_delim_char(&children[0], arena, depth + 1)
        }
        MathNode::MathRef(mid) => {
            let m = arena?.maths.get(mid)?;
            if m.nodes.len() == 1 {
                empty_single_delim_char(&m.nodes[0], arena, depth + 1)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn empty_single_delim_or_script_char<'a>(
    node: &'a MathNode,
    arena: Option<&'a DocumentArena>,
) -> Option<&'a str> {
    if let Some(ch) = empty_single_delim_char(node, arena, 0) {
        return Some(ch);
    }
    if let MathNode::Scripts { base, .. } = node {
        return empty_single_delim_char(base, arena, 0);
    }
    None
}

fn matching_big_close_delim(open: &str) -> Option<&'static str> {
    match open {
        "(" => Some(")"),
        "[" => Some("]"),
        "{" => Some("}"),
        "⟨" => Some("⟩"),
        "⌊" => Some("⌋"),
        "⌈" => Some("⌉"),
        "|" => Some("|"),
        "‖" => Some("‖"),
        _ => None,
    }
}

fn find_matching_big_close(
    rest: &[MathNode],
    open_ch: &str,
    close_ch: &str,
    arena: Option<&DocumentArena>,
) -> Option<usize> {
    let symmetric = open_ch == close_ch;
    let mut depth = 0usize;
    for (idx, n) in rest.iter().enumerate() {
        if let Some(ch) = empty_single_delim_or_script_char(n, arena) {
            if symmetric {
                if ch == close_ch && idx > 0 {
                    return Some(idx);
                }
            } else if ch == open_ch {
                depth += 1;
            } else if ch == close_ch {
                if depth == 0 {
                    return Some(idx);
                }
                depth -= 1;
            }
        }
    }
    None
}

fn is_nary_node(node: &MathNode) -> bool {
    match node {
        MathNode::Symbol {
            is_large_op: true, ..
        } => true,
        MathNode::Scripts { base, .. } => matches!(
            base.as_ref(),
            MathNode::Symbol {
                is_large_op: true,
                ..
            }
        ),
        _ => false,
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
        MathNode::Scripts {
            base,
            sub,
            sup,
            limits_mode: script_lim,
        } => match base.as_ref() {
            MathNode::Symbol {
                text,
                is_large_op: true,
                limits_mode,
                ..
            } => (
                text.as_str(),
                sub.as_deref(),
                sup.as_deref(),
                if *script_lim >= 0x80 {
                    *script_lim & 0x03
                } else {
                    *limits_mode
                },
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
    // Attach immediate single non-nary operand if available; keep empty body before
    // another n-ary operator (e.g. `\sum_i \sum_j`) or an opening `\Big`-style empty
    // delimiter so it can pair with its closing delimiter in the outer loop.
    if slice.len() > 1
        && !is_nary_node(&slice[1])
        && empty_single_delim_char(&slice[1], arena, 0).is_none()
    {
        emit_node(out, &slice[1], is_display, arena);
        out.push_str("</m:e></m:nary>");
        return Some(2);
    }
    out.push_str("</m:e></m:nary>");
    Some(1)
}

/// Zero-width space OMML run emitted when a script's `<m:e>` (or script argument)
/// would otherwise be empty, preventing Word/WPS from drawing a dotted `⬚` placeholder box.
const OMML_EMPTY_BASE_ZWS: &str = "<m:r><m:t>&#x200B;</m:t></m:r>";

fn emit_non_empty_script_base(
    out: &mut String,
    base: &MathNode,
    is_display: bool,
    arena: Option<&DocumentArena>,
) {
    let before = out.len();
    emit_node(out, base, is_display, arena);
    if out.len() == before {
        out.push_str(OMML_EMPTY_BASE_ZWS);
    }
}

fn emit_non_empty_math_nodes(
    out: &mut String,
    nodes: &[MathNode],
    is_display: bool,
    arena: Option<&DocumentArena>,
) {
    let before = out.len();
    emit_nodes(out, nodes, is_display, arena);
    if out.len() == before {
        out.push_str(OMML_EMPTY_BASE_ZWS);
    }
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
        MathNode::Scripts {
            base,
            sub,
            sup,
            limits_mode,
        } => {
            let use_vert_limits = matches!(base.as_ref(), MathNode::GroupChr { .. })
                || *limits_mode == 0x81
                || (is_display && *limits_mode == 0x80);
            if use_vert_limits {
                match (sub, sup) {
                    (Some(sb), Some(sp)) => {
                        out.push_str("<m:limUpp><m:e><m:limLow><m:e>");
                        emit_non_empty_script_base(out, base, is_display, arena);
                        out.push_str("</m:e><m:lim>");
                        emit_non_empty_math_nodes(out, sb, false, arena);
                        out.push_str("</m:lim></m:limLow></m:e><m:lim>");
                        emit_non_empty_math_nodes(out, sp, false, arena);
                        out.push_str("</m:lim></m:limUpp>");
                    }
                    (Some(sb), None) => {
                        out.push_str("<m:limLow><m:e>");
                        emit_non_empty_script_base(out, base, is_display, arena);
                        out.push_str("</m:e><m:lim>");
                        emit_non_empty_math_nodes(out, sb, false, arena);
                        out.push_str("</m:lim></m:limLow>");
                    }
                    (None, Some(sp)) => {
                        out.push_str("<m:limUpp><m:e>");
                        emit_non_empty_script_base(out, base, is_display, arena);
                        out.push_str("</m:e><m:lim>");
                        emit_non_empty_math_nodes(out, sp, false, arena);
                        out.push_str("</m:lim></m:limUpp>");
                    }
                    (None, None) => emit_node(out, base, is_display, arena),
                }
            } else {
                match (sub, sup) {
                    (Some(sb), Some(sp)) => {
                        out.push_str("<m:sSubSup><m:e>");
                        emit_non_empty_script_base(out, base, is_display, arena);
                        out.push_str("</m:e><m:sub>");
                        emit_non_empty_math_nodes(out, sb, false, arena);
                        out.push_str("</m:sub><m:sup>");
                        emit_non_empty_math_nodes(out, sp, false, arena);
                        out.push_str("</m:sup></m:sSubSup>");
                    }
                    (Some(sb), None) => {
                        out.push_str("<m:sSub><m:e>");
                        emit_non_empty_script_base(out, base, is_display, arena);
                        out.push_str("</m:e><m:sub>");
                        emit_non_empty_math_nodes(out, sb, false, arena);
                        out.push_str("</m:sub></m:sSub>");
                    }
                    (None, Some(sp)) => {
                        out.push_str("<m:sSup><m:e>");
                        emit_non_empty_script_base(out, base, is_display, arena);
                        out.push_str("</m:e><m:sup>");
                        emit_non_empty_math_nodes(out, sp, false, arena);
                        out.push_str("</m:sup></m:sSup>");
                    }
                    (None, None) => emit_node(out, base, is_display, arena),
                }
            }
        }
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
        MathNode::GroupChr { base, is_over } => {
            out.push_str("<m:groupChr><m:groupChrPr><m:chr m:val=\"");
            out.push_str(if *is_over { "⏞" } else { "⏟" });
            out.push_str("\"/><m:pos m:val=\"");
            out.push_str(if *is_over { "top" } else { "bot" });
            out.push_str("\"/><m:vertJc m:val=\"");
            out.push_str(if *is_over { "bot" } else { "top" });
            out.push_str("\"/></m:groupChrPr><m:e>");
            emit_nodes(out, base, is_display, arena);
            out.push_str("</m:e></m:groupChr>");
        }
        MathNode::Delimiter { left, right, body } => {
            if body.is_empty() {
                // Unpaired TeX `\big`/`\Big` standalone sizing delimiter: emit plain symbol
                // instead of an empty `<m:d><m:e/></m:d>` box which renders an ugly gap in Word.
                if let Some(l) = left.as_deref()
                    && !l.is_empty()
                {
                    emit_math_run(out, l, MathVariant::Plain);
                }
                if let Some(r) = right.as_deref()
                    && !r.is_empty()
                {
                    emit_math_run(out, r, MathVariant::Plain);
                }
            } else {
                emit_delim_open(out, left.as_deref(), right.as_deref());
                emit_nodes(out, body, is_display, arena);
                out.push_str("</m:e></m:d>");
            }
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
                emit_table_ref_omml(out, *tbl_id, ar, is_display);
            }
        }
        MathNode::MathRef(mid) => {
            if let Some(ar) = arena
                && let Some(nested) = ar.maths.get(mid)
            {
                emit_nodes_rec(out, &nested.nodes, is_display, arena, 1);
            }
        }
        MathNode::RadicalJoin => {}
    }
}

fn is_eqarr_env(env_name: &str) -> bool {
    matches!(
        env_name.to_ascii_lowercase().as_str(),
        "aligned"
            | "alignedat"
            | "split"
            | "gathered"
            | "align"
            | "align*"
            | "gather"
            | "gather*"
            | "eqnarray"
            | "eqnarray*"
            | "equation"
            | "equation*"
    )
}

fn emit_table_ref_omml(out: &mut String, tbl_id: u32, arena: &DocumentArena, is_display: bool) {
    emit_table_ref_omml_rec(out, tbl_id, arena, 0, is_display);
}

fn emit_table_ref_omml_rec(
    out: &mut String,
    tbl_id: u32,
    arena: &DocumentArena,
    depth: u8,
    is_display: bool,
) {
    if depth > 8 {
        return;
    }
    let Some(tbl) = arena.tables.get(&tbl_id) else {
        return;
    };

    if is_display && is_eqarr_env(&tbl.env_name) {
        out.push_str("<m:eqArr>");
        emit_eqarr_table_rows(out, tbl_id, arena, depth);
        out.push_str("</m:eqArr>");
    } else {
        out.push_str("<m:m>");
        let mut emitted_rows = 0usize;
        let mut row_buf = String::new();
        for row in &tbl.rows {
            row_buf.clear();
            let mut row_has_content = false;
            row_buf.push_str("<m:mr>");
            for cell in &row.cells {
                row_buf.push_str("<m:e>");
                let mut cell_has_content = false;
                emit_math_cell_inlines(
                    &mut row_buf,
                    &cell.block_handles,
                    arena,
                    &mut cell_has_content,
                    depth,
                );
                row_has_content |= cell_has_content;
                row_buf.push_str("</m:e>");
            }
            row_buf.push_str("</m:mr>");
            if row_has_content {
                out.push_str(&row_buf);
                emitted_rows += 1;
            }
        }
        if emitted_rows == 0 {
            out.push_str("<m:mr><m:e/></m:mr>");
        }
        out.push_str("</m:m>");
    }
}

fn emit_eqarr_table_rows(out: &mut String, tbl_id: u32, arena: &DocumentArena, depth: u8) {
    if depth > 8 {
        return;
    }
    let Some(tbl) = arena.tables.get(&tbl_id) else {
        return;
    };
    for row in &tbl.rows {
        // Only flatten a row into a nested eqArr when the row contains NO sibling
        // non-empty math/text content outside the nested eqArr table (e.g. `split`
        // inside `equation`, NOT a row that merely contains `\substack` in a subscript).
        let mut has_nested_eqarr = false;
        let mut has_sibling_content = false;
        for c in &row.cells {
            for &(k, hid) in &c.block_handles {
                if k == ANCHOR_TABLE_START
                    && hid != tbl_id
                    && arena
                        .tables
                        .get(&hid)
                        .is_some_and(|st| is_eqarr_env(&st.env_name))
                {
                    has_nested_eqarr = true;
                } else if (k == ANCHOR_MATH
                    && arena.maths.get(&hid).is_some_and(|m| !m.nodes.is_empty()))
                    || (k == ANCHOR_PAR
                        && arena
                            .paragraphs
                            .get(&hid)
                            .is_some_and(|p| !p.is_effectively_empty()))
                {
                    has_sibling_content = true;
                }
            }
        }
        let mut flattened_sub_eqarr = false;
        if has_nested_eqarr && !has_sibling_content {
            for cell in &row.cells {
                for &(k, hid) in &cell.block_handles {
                    if k == ANCHOR_TABLE_START
                        && hid != tbl_id
                        && arena
                            .tables
                            .get(&hid)
                            .is_some_and(|st| is_eqarr_env(&st.env_name))
                    {
                        emit_eqarr_table_rows(out, hid, arena, depth + 1);
                        flattened_sub_eqarr = true;
                    }
                }
            }
        }
        if flattened_sub_eqarr {
            continue;
        }
        let mut has_content = false;
        let mut row_xml = String::new();
        for cell in &row.cells {
            emit_math_cell_inlines(
                &mut row_xml,
                &cell.block_handles,
                arena,
                &mut has_content,
                depth,
            );
        }
        if has_content {
            out.push_str("<m:e>");
            out.push_str(&row_xml);
            out.push_str("</m:e>");
        }
    }
}

fn emit_math_cell_inlines(
    out: &mut String,
    handles: &[(u8, u32)],
    arena: &DocumentArena,
    has_content: &mut bool,
    depth: u8,
) {
    for &(kind, hid) in handles {
        if kind == ANCHOR_MATH
            && let Some(m) = arena.maths.get(&hid)
            && !m.nodes.is_empty()
        {
            *has_content = true;
            emit_nodes(out, &m.nodes, true, Some(arena));
        } else if kind == ANCHOR_TABLE_START && depth < 8 {
            if arena.tables.contains_key(&hid) {
                *has_content = true;
                emit_table_ref_omml_rec(out, hid, arena, depth + 1, false);
            }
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

    #[test]
    fn fuses_mapsto_and_unwraps_nested_split_equation() {
        let mut b = MathTreeBuilder::new(20, false);
        b.push_op(MATH_OP_SYMBOL, b'V' as u32, (16 << 8) | 1, "cmmi10");
        b.push_op(MATH_OP_SYMBOL, 0x37, (19 << 8) | 2, "cmsy10");
        b.push_op(MATH_OP_SYMBOL, 0x21, (19 << 8) | 2, "cmsy10");
        b.push_op(MATH_OP_SYMBOL, b'W' as u32, (16 << 8) | 1, "cmmi10");
        let m = b.finish();
        let mut xml = String::new();
        emit_inline_omml(&mut xml, &m, None);
        assert!(xml.contains("↦"), "{xml}");
        assert!(!xml.contains("7"), "{xml}");

        // Nested split inside equation with (3) eqno
        let mut arena = DocumentArena::default();
        arena.maths.insert(20, m);
        arena.tables.insert(
            30,
            crate::ir::CapturedTable {
                id: 30,
                env_name: "split".to_owned(),
                is_math_align: true,
                rows: vec![crate::ir::CapturedTableRow {
                    cells: vec![crate::ir::CapturedTableCell {
                        colspan: 1,
                        align: crate::ir::CellAlign::Left,
                        block_handles: vec![(ANCHOR_MATH, 20)],
                    }],
                    top_rule_sp: 0,
                    bottom_rule_sp: 0,
                }],
                pending_top_rule_sp: 0,
            },
        );
        let mut eqno_par = crate::ir::CapturedParagraph::new(
            40,
            crate::ir::BlockRole::Paragraph,
            "equation".to_owned(),
            String::new(),
            655360,
            true,
        );
        eqno_par.inlines.push(InlineNode::Text {
            text: "(3)".to_owned(),
            style: crate::ir::RunStyle::default(),
        });
        arena.paragraphs.insert(40, eqno_par);
        arena.tables.insert(
            31,
            crate::ir::CapturedTable {
                id: 31,
                env_name: "equation".to_owned(),
                is_math_align: true,
                rows: vec![crate::ir::CapturedTableRow {
                    cells: vec![
                        crate::ir::CapturedTableCell {
                            colspan: 1,
                            align: crate::ir::CellAlign::Center,
                            block_handles: vec![(ANCHOR_TABLE_START, 30)],
                        },
                        crate::ir::CapturedTableCell {
                            colspan: 1,
                            align: crate::ir::CellAlign::Right,
                            block_handles: vec![(ANCHOR_PAR, 40)],
                        },
                    ],
                    top_rule_sp: 0,
                    bottom_rule_sp: 0,
                }],
                pending_top_rule_sp: 0,
            },
        );
        let mut outer_b = MathTreeBuilder::new(21, true);
        outer_b.push_op(MATH_OP_TABLE_REF, 31, 0, "");
        let outer = outer_b.finish();
        let mut dxml = String::new();
        emit_display_omml_paragraph(&mut dxml, &outer, true, Some(&arena));
        assert!(dxml.contains("<m:eqArr>"), "{dxml}");
        assert!(dxml.contains("↦"), "{dxml}");
        assert!(dxml.contains("(3)"), "{dxml}");
    }

    #[test]
    fn emits_underbrace_groupchr_and_long_arrows() {
        let mut b = MathTreeBuilder::new(50, true);
        b.push_op(MATH_OP_GROUPCHR_START, 0, 0, "");
        b.push_op(MATH_OP_SYMBOL, b'a' as u32, (16 << 8) | 1, "cmmi10");
        b.push_op(MATH_OP_GROUPCHR_END, 0, 0, "");
        b.push_op(MATH_OP_SUB_START, 0, 0, "");
        b.push_op(MATH_OP_TEXT, 0, 0, "reach term");
        b.push_op(MATH_OP_SUB_END, 0, 0, "");
        b.push_op(MATH_OP_SYMBOL, 0x00, (19 << 8) | 2, "cmsy10"); // −
        b.push_op(MATH_OP_SYMBOL, 0x21, (19 << 8) | 2, "cmsy10"); // →
        let m = b.finish();
        let mut xml = String::new();
        emit_inline_omml(&mut xml, &m, None);
        assert!(xml.contains("<m:limLow><m:e><m:groupChr>"), "{xml}");
        assert!(xml.contains("m:val=\"⏟\""), "{xml}");
        assert!(xml.contains("reach term"), "{xml}");
        assert!(xml.contains("⟶"), "{xml}");
    }

    #[test]
    fn fuses_latex_cancel_notin_and_preserves_slash_abs() {
        let mut slash_b = MathTreeBuilder::new(60, false);
        slash_b.push_op(MATH_OP_SYMBOL, b'/' as u32, 16 << 8, "cmr10");
        let mut in_b = MathTreeBuilder::new(61, false);
        in_b.push_op(MATH_OP_SYMBOL, 0x32, (19 << 8) | 2, "cmsy10"); // ∈
        let mut arena = DocumentArena::default();
        arena.maths.insert(60, slash_b.finish());
        arena.maths.insert(61, in_b.finish());

        // \notin via \ooalign -> [MathRef("/"), MathRef("∈")] -> ∉
        let mut b = MathTreeBuilder::new(62, false);
        b.push_op(MATH_OP_SYMBOL, b'x' as u32, (16 << 8) | 1, "cmmi10");
        b.push_op(MATH_OP_MATH_REF, 60, 0, "");
        b.push_op(MATH_OP_MATH_REF, 61, 0, "");
        b.push_op(MATH_OP_SYMBOL, b'Q' as u32, (16 << 8) | 1, "cmmi10");
        let mut xml = String::new();
        emit_inline_omml(&mut xml, &b.finish(), Some(&arena));
        assert!(xml.contains("∉"), "{xml}");
        assert!(!xml.contains(">/<"), "{xml}");

        // 1/|x| must NOT fuse `/` + `|` into `∤`
        let mut b2 = MathTreeBuilder::new(63, false);
        b2.push_op(MATH_OP_SYMBOL, b'1' as u32, 16 << 8, "cmr10");
        b2.push_op(MATH_OP_SYMBOL, b'/' as u32, 16 << 8, "cmr10");
        b2.push_op(MATH_OP_SYMBOL, 0x6A, (16 << 8) | 2, "cmsy10"); // |
        b2.push_op(MATH_OP_SYMBOL, b'x' as u32, (16 << 8) | 1, "cmmi10");
        b2.push_op(MATH_OP_SYMBOL, 0x6A, (16 << 8) | 2, "cmsy10"); // |
        let mut xml2 = String::new();
        emit_inline_omml(&mut xml2, &b2.finish(), Some(&arena));
        assert!(xml2.contains(">/<"), "{xml2}");
        assert!(!xml2.contains("∤"), "{xml2}");
    }

    #[test]
    fn emits_vertical_limits_for_stackrel_and_adjacent_nary_sums() {
        // \stackrel{\sum}{s_1 s_2} -> <m:limUpp><m:e>s_1 s_2</m:e><m:lim>...</m:lim></m:limUpp>
        let mut b = MathTreeBuilder::new(70, true);
        b.push_op(MATH_OP_TEXT, 0, 0, "s1s2");
        b.push_op(MATH_OP_SUP_START, 0x81, 0, "");
        b.push_op(MATH_OP_SYMBOL, 0x50, (17 << 8) | 3, "cmex10"); // ∑
        b.push_op(MATH_OP_SUP_END, 0, 0, "");
        let mut xml = String::new();
        emit_inline_omml(&mut xml, &b.finish(), None);
        assert!(xml.contains("<m:limUpp><m:e>"), "{xml}");
        assert!(xml.contains("s1s2"), "{xml}");
        assert!(xml.contains("∑"), "{xml}");

        // Adjacent \sum_{i=1}^B \sum_{j=1}^M x -> TWO <m:nary> elements
        let mut b2 = MathTreeBuilder::new(71, true);
        b2.push_op(MATH_OP_OP_LIMITS, 0, 0, "");
        b2.push_op(MATH_OP_SYMBOL, 0x50, (17 << 8) | 3, "cmex10");
        b2.push_op(MATH_OP_SUB_START, 0x80, 0, "");
        b2.push_op(MATH_OP_SYMBOL, b'i' as u32, (16 << 8) | 1, "cmmi10");
        b2.push_op(MATH_OP_SUB_END, 0, 0, "");
        b2.push_op(MATH_OP_OP_LIMITS, 0, 0, "");
        b2.push_op(MATH_OP_SYMBOL, 0x50, (17 << 8) | 3, "cmex10");
        b2.push_op(MATH_OP_SUB_START, 0x80, 0, "");
        b2.push_op(MATH_OP_SYMBOL, b'j' as u32, (16 << 8) | 1, "cmmi10");
        b2.push_op(MATH_OP_SUB_END, 0, 0, "");
        b2.push_op(MATH_OP_SYMBOL, b'x' as u32, (16 << 8) | 1, "cmmi10");
        let mut xml2 = String::new();
        emit_display_omml_paragraph(&mut xml2, &b2.finish(), false, None);
        assert_eq!(xml2.matches("<m:nary>").count(), 2, "{xml2}");
    }

    #[test]
    fn fills_empty_script_base_with_zero_width_space() {
        // {}^{14}\mathrm{C} -> empty-base <m:sSup> gets ZWS in <m:e>
        let mut b = MathTreeBuilder::new(80, false);
        b.push_op(MATH_OP_SUP_START, 0, 0, "");
        b.push_op(MATH_OP_SYMBOL, b'1' as u32, 16 << 8, "cmr10");
        b.push_op(MATH_OP_SYMBOL, b'4' as u32, 16 << 8, "cmr10");
        b.push_op(MATH_OP_SUP_END, 0, 0, "");
        b.push_op(MATH_OP_SYMBOL, b'C' as u32, 16 << 8, "cmr10");
        let mut xml = String::new();
        emit_inline_omml(&mut xml, &b.finish(), None);
        assert!(
            xml.contains("<m:sSup><m:e><m:r><m:t>&#x200B;</m:t></m:r></m:e><m:sup>"),
            "{xml}"
        );
        assert!(!xml.contains("<m:e></m:e>"), "{xml}");

        // {}_{6}^{14}\mathrm{C} -> empty-base <m:sSubSup> gets ZWS in <m:e>
        let mut b2 = MathTreeBuilder::new(81, false);
        b2.push_op(MATH_OP_SUB_START, 0, 0, "");
        b2.push_op(MATH_OP_SYMBOL, b'6' as u32, 16 << 8, "cmr10");
        b2.push_op(MATH_OP_SUB_END, 0, 0, "");
        b2.push_op(MATH_OP_SUP_START, 0, 0, "");
        b2.push_op(MATH_OP_SYMBOL, b'1' as u32, 16 << 8, "cmr10");
        b2.push_op(MATH_OP_SYMBOL, b'4' as u32, 16 << 8, "cmr10");
        b2.push_op(MATH_OP_SUP_END, 0, 0, "");
        b2.push_op(MATH_OP_SYMBOL, b'C' as u32, 16 << 8, "cmr10");
        let mut xml2 = String::new();
        emit_inline_omml(&mut xml2, &b2.finish(), None);
        assert!(
            xml2.contains("<m:sSubSup><m:e><m:r><m:t>&#x200B;</m:t></m:r></m:e><m:sub>"),
            "{xml2}"
        );

        // {}_{2}X -> empty-base <m:sSub> gets ZWS in <m:e>
        let mut b3 = MathTreeBuilder::new(82, false);
        b3.push_op(MATH_OP_SUB_START, 0, 0, "");
        b3.push_op(MATH_OP_SYMBOL, b'2' as u32, 16 << 8, "cmr10");
        b3.push_op(MATH_OP_SUB_END, 0, 0, "");
        b3.push_op(MATH_OP_SYMBOL, b'X' as u32, (16 << 8) | 1, "cmmi10");
        let mut xml3 = String::new();
        emit_inline_omml(&mut xml3, &b3.finish(), None);
        assert!(
            xml3.contains("<m:sSub><m:e><m:r><m:t>&#x200B;</m:t></m:r></m:e><m:sub>"),
            "{xml3}"
        );

        // Normal x^2 must NOT inject a zero-width space
        let mut b4 = MathTreeBuilder::new(83, false);
        b4.push_op(MATH_OP_SYMBOL, b'x' as u32, (16 << 8) | 1, "cmmi10");
        b4.push_op(MATH_OP_SUP_START, 0, 0, "");
        b4.push_op(MATH_OP_SYMBOL, b'2' as u32, 16 << 8, "cmr10");
        b4.push_op(MATH_OP_SUP_END, 0, 0, "");
        let mut xml4 = String::new();
        emit_inline_omml(&mut xml4, &b4.finish(), None);
        assert!(!xml4.contains("&#x200B;"), "{xml4}");
    }
}
