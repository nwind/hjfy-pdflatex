//! Global stateful DOCX IR collector driven by `pdfTeX` C hooks via FFI.
//!
//! Responsibilities:
//! - Stores pre-layout captures (paragraphs, math `noad` trees, `\halign` tables,
//!   footnotes, images) in an arena keyed by `HandleId`.
//! - Classifies paragraph semantic roles (`Title`, `Author`, `Heading(1..4)`,
//!   `Abstract`, `ListItem`, `Caption`, `Quote`, `CodeBlock`, `BibliographyItem`).
//! - Filters all captures through `pdfshipout()` anchor commits so measurement
//!   boxes (`tabularx`, `amsmath`, `\settowidth`) and running headers/footers
//!   never pollute the final DOCX.
//! - Supports `--hjfy-docx-only` cleanup of the temporary PDF after `.docx`
//!   emission succeeds.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::ir::{
    ANCHOR_DISPLAY_MATH_END, ANCHOR_FOOTNOTE, ANCHOR_IMAGE, ANCHOR_MATH, ANCHOR_PAR,
    ANCHOR_TABLE_END, ANCHOR_TABLE_START, BlockRole, CapturedFootnote, CapturedImage,
    CapturedParagraph, CapturedTable, CapturedTableCell, CapturedTableRow, CellAlign,
    CommittedBlock, HandleId, InlineNode, LinkTarget, ParAlign, RunStyle,
};
use crate::math_noad::{CapturedMath, MathTreeBuilder};
use crate::ooxml::{DocxError, DocumentArena, write_docx};
use crate::tex_encoding::{compose_tex_accent, decode_text_char, is_accent_slot};

static DOCX_ENABLED: AtomicBool = AtomicBool::new(false);
static COLLECTOR: OnceLock<Mutex<DocxCollector>> = OnceLock::new();

#[derive(Debug, Clone)]
pub struct DocxConfig {
    pub output_path: PathBuf,
    pub docx_only: bool,
    pub enable_pdf_raster: bool,
    pub force_single_column: bool,
}

impl DocxConfig {
    pub fn new(output_path: PathBuf) -> Self {
        Self {
            output_path,
            docx_only: false,
            enable_pdf_raster: true,
            force_single_column: false,
        }
    }
}

struct DocxCollector {
    config: DocxConfig,
    next_id: HandleId,
    paragraphs: HashMap<HandleId, CapturedParagraph>,
    math_builders: HashMap<HandleId, MathTreeBuilder>,
    maths: HashMap<HandleId, CapturedMath>,
    tables: HashMap<HandleId, CapturedTable>,
    images: HashMap<HandleId, CapturedImage>,
    footnotes: HashMap<HandleId, CapturedFootnote>,
    /// Anchors owned by a parent paragraph or table cell, so shipout doesn't
    /// re-emit them as standalone top-level blocks.
    owned_by_parent: HashSet<(u8, HandleId)>,
    /// Already committed top-level anchors to guard against `\copy` duplicates.
    committed_set: HashSet<(u8, HandleId)>,
    committed: Vec<CommittedBlock>,
    /// Active skip depth while shipout walker is inside an already-committed table
    /// or display math box.
    shipout_skip_table_depth: u32,
    shipout_skip_math_depth: u32,
    /// Vertical-mode `pdf_dest_node` names seen at shipout awaiting the next committed paragraph.
    pending_shipout_dests: Vec<String>,
    /// Whether LaTeX `\if@twocolumn` was detected as true during shipout.
    detected_two_column: bool,
    /// Recorded PDF output path from `pdfTeX` for `--hjfy-docx-only` cleanup.
    pdf_output_path: Option<PathBuf>,
    finalized: bool,
}

impl DocxCollector {
    fn new(config: DocxConfig) -> Self {
        Self {
            config,
            next_id: 1,
            paragraphs: HashMap::new(),
            math_builders: HashMap::new(),
            maths: HashMap::new(),
            tables: HashMap::new(),
            images: HashMap::new(),
            footnotes: HashMap::new(),
            owned_by_parent: HashSet::new(),
            committed_set: HashSet::new(),
            committed: Vec::new(),
            shipout_skip_table_depth: 0,
            shipout_skip_math_depth: 0,
            pending_shipout_dests: Vec::new(),
            detected_two_column: false,
            pdf_output_path: None,
            finalized: false,
        }
    }

    fn reset(&mut self, config: DocxConfig) {
        self.config = config;
        self.next_id = 1;
        self.paragraphs.clear();
        self.math_builders.clear();
        self.maths.clear();
        self.tables.clear();
        self.images.clear();
        self.footnotes.clear();
        self.owned_by_parent.clear();
        self.committed_set.clear();
        self.committed.clear();
        self.shipout_skip_table_depth = 0;
        self.shipout_skip_math_depth = 0;
        self.pending_shipout_dests.clear();
        self.detected_two_column = false;
        self.pdf_output_path = None;
        self.finalized = false;
    }

    fn alloc_id(&mut self) -> HandleId {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        id
    }

    fn begin_par(
        &mut self,
        env_name: &str,
        macro_chain: &str,
        font_size_sp: i32,
        list_depth: u8,
        is_restricted_cell: bool,
        align: u8,
    ) -> HandleId {
        let id = self.alloc_id();
        let role = if is_restricted_cell {
            BlockRole::Paragraph
        } else {
            classify_block_role(env_name, macro_chain, font_size_sp, list_depth)
        };
        let mut par = CapturedParagraph::new(
            id,
            role,
            env_name.trim().to_owned(),
            macro_chain.trim().to_owned(),
            font_size_sp,
            is_restricted_cell,
        );
        par.list_depth = list_depth;
        par.align = ParAlign::from_u8(align);
        self.paragraphs.insert(id, par);
        id
    }

    #[allow(clippy::too_many_arguments)]
    fn par_push_char(
        &mut self,
        par_id: HandleId,
        cp: u32,
        is_cjk: bool,
        tex_font_name: &str,
        nfss_fam: &str,
        nfss_ser: &str,
        nfss_shp: &str,
        font_size_sp: i32,
        vshift_sp: i32,
    ) {
        let Some(par) = self.paragraphs.get_mut(&par_id) else {
            return;
        };

        // Check if this character completes a pending TeX `\accent`.
        if let Some((acc_cp, acc_font)) = par.pending_accent.take() {
            if let Some(decoded_base) = decode_text_char(cp, is_cjk, tex_font_name)
                && let Some(base_ch) = decoded_base.chars().next()
                && let Some(composed) = compose_tex_accent(acc_cp, &acc_font, base_ch)
            {
                let mut style = RunStyle::from_nfss(
                    nfss_fam,
                    nfss_ser,
                    nfss_shp,
                    tex_font_name,
                    font_size_sp,
                );
                style.vshift_sp = vshift_sp;
                par.push_inline(InlineNode::Text {
                    text: composed,
                    style,
                });
                return;
            }
            // Fallback: flush pending accent as standalone if composition didn't match.
            if let Some(acc_txt) = decode_text_char(acc_cp, false, &acc_font) {
                par.push_inline(InlineNode::Text {
                    text: acc_txt,
                    style: RunStyle {
                        vshift_sp,
                        ..Default::default()
                    },
                });
            }
        }

        if !is_cjk && is_accent_slot(cp, tex_font_name) {
            par.pending_accent = Some((cp, tex_font_name.to_owned()));
            return;
        }

        let Some(text) = decode_text_char(cp, is_cjk, tex_font_name) else {
            return;
        };
        let mut style =
            RunStyle::from_nfss(nfss_fam, nfss_ser, nfss_shp, tex_font_name, font_size_sp);
        style.vshift_sp = vshift_sp;
        par.push_inline(InlineNode::Text { text, style });
    }

    fn par_push_space(&mut self, par_id: HandleId) {
        let Some(par) = self.paragraphs.get_mut(&par_id) else {
            return;
        };
        if let Some((acc_cp, acc_font)) = par.pending_accent.take()
            && let Some(acc_txt) = decode_text_char(acc_cp, false, &acc_font)
        {
            par.push_inline(InlineNode::Text {
                text: acc_txt,
                style: RunStyle::default(),
            });
        }
        let is_code = par.role == BlockRole::CodeBlock;
        let target = if let Some((_, ref mut children)) = par.active_link {
            children
        } else {
            &mut par.inlines
        };
        let needs_space = if is_code {
            true
        } else {
            match target.last() {
                None => false,
                Some(InlineNode::Text { text, .. }) => !text.ends_with(' '),
                Some(InlineNode::LineBreak) => false,
                Some(_) => true,
            }
        };
        if needs_space {
            let style = match target.last() {
                Some(InlineNode::Text { style, .. }) => {
                    let mut s = style.clone();
                    if s.vshift_sp != 0 || s.superscript || s.subscript {
                        s.vshift_sp = 0;
                        s.superscript = false;
                        s.subscript = false;
                        s.font_size_half_pt = None;
                    }
                    s
                }
                _ => RunStyle {
                    monospace: is_code,
                    ..Default::default()
                },
            };
            par.push_inline(InlineNode::Text {
                text: " ".to_owned(),
                style,
            });
        }
    }

    fn par_push_math_ref(
        &mut self,
        par_id: HandleId,
        math_id: HandleId,
        is_display: bool,
        vshift_sp: i32,
    ) {
        self.owned_by_parent.insert((ANCHOR_MATH, math_id));
        if let Some(par) = self.paragraphs.get_mut(&par_id) {
            par.push_inline(InlineNode::Math {
                math_id,
                is_display,
                vshift_sp,
            });
        }
    }

    fn par_push_image_ref(&mut self, par_id: HandleId, image_id: HandleId) {
        self.owned_by_parent.insert((ANCHOR_IMAGE, image_id));
        if let Some(par) = self.paragraphs.get_mut(&par_id) {
            par.push_inline(InlineNode::Image { image_id });
        }
    }

    fn par_push_footnote_ref(&mut self, par_id: HandleId, footnote_id: HandleId) {
        self.owned_by_parent.insert((ANCHOR_FOOTNOTE, footnote_id));
        if let Some(par) = self.paragraphs.get_mut(&par_id) {
            par.push_inline(InlineNode::FootnoteRef { footnote_id });
        }
    }

    fn par_push_link_start(&mut self, par_id: HandleId, target: &str, is_external: bool) {
        if let Some(par) = self.paragraphs.get_mut(&par_id) {
            let lt = if is_external {
                LinkTarget::External(target.to_owned())
            } else {
                LinkTarget::Internal(target.to_owned())
            };
            par.start_link(lt);
        }
    }

    fn par_push_link_end(&mut self, par_id: HandleId) {
        if let Some(par) = self.paragraphs.get_mut(&par_id) {
            par.end_link();
        }
    }

    fn par_push_dest(&mut self, par_id: HandleId, name: &str) {
        if !name.is_empty()
            && let Some(par) = self.paragraphs.get_mut(&par_id)
            && !par.bookmarks.iter().any(|b| b == name)
        {
            par.bookmarks.push(name.to_owned());
        }
    }

    fn end_par(&mut self, par_id: HandleId) {
        let first_is_math_bullet = self.paragraphs.get(&par_id).is_some_and(|par| {
            matches!(par.inlines.first(), Some(InlineNode::Math { math_id, .. }) if self.maths.get(math_id).is_some_and(|m| {
                m.nodes.len() == 1
                    && matches!(
                        &m.nodes[0],
                        crate::math_noad::MathNode::Symbol { text, .. }
                            if matches!(text.as_str(), "•" | "◦" | "▪" | "‣" | "·" | "−" | "–" | "-")
                    )
            }))
        });
        if let Some(par) = self.paragraphs.get_mut(&par_id) {
            if let Some((acc_cp, acc_font)) = par.pending_accent.take()
                && let Some(acc_txt) = decode_text_char(acc_cp, false, &acc_font)
            {
                par.push_inline(InlineNode::Text {
                    text: acc_txt,
                    style: RunStyle::default(),
                });
            }
            par.end_link();
            refine_paragraph_post_capture(par, first_is_math_bullet);
        }
    }

    fn math_begin(&mut self, is_display: bool) -> HandleId {
        let id = self.alloc_id();
        self.math_builders
            .insert(id, MathTreeBuilder::new(id, is_display));
        id
    }

    fn math_push_op(&mut self, math_id: HandleId, tag: u8, a: u32, b: u32, s: &str) {
        if let Some(builder) = self.math_builders.get_mut(&math_id) {
            builder.push_op(tag, a, b, s);
        }
    }

    fn math_end(&mut self, math_id: HandleId) {
        if let Some(builder) = self.math_builders.remove(&math_id) {
            self.maths.insert(math_id, builder.finish());
        }
    }

    fn table_begin(&mut self, env_name: &str, is_math_align: bool) -> HandleId {
        let id = self.alloc_id();
        let env_clean = env_name.trim().to_owned();
        let math_env = is_math_align || is_math_align_env(&env_clean);
        self.tables.insert(
            id,
            CapturedTable {
                id,
                env_name: env_clean,
                is_math_align: math_env,
                rows: Vec::new(),
                pending_top_rule_sp: 0,
            },
        );
        id
    }

    fn table_rule(&mut self, tbl_id: HandleId, height_sp: i32) {
        let Some(tbl) = self.tables.get_mut(&tbl_id) else {
            return;
        };
        let rule_h = height_sp.max(26214); // default ~0.4pt
        if let Some(last_row) = tbl.rows.last_mut() {
            last_row.bottom_rule_sp = last_row.bottom_rule_sp.max(rule_h);
        }
        tbl.pending_top_rule_sp = tbl.pending_top_rule_sp.max(rule_h);
    }

    fn table_row_begin(&mut self, tbl_id: HandleId) {
        if let Some(tbl) = self.tables.get_mut(&tbl_id) {
            let top = tbl.pending_top_rule_sp;
            tbl.pending_top_rule_sp = 0;
            tbl.rows.push(CapturedTableRow {
                cells: Vec::new(),
                top_rule_sp: top,
                bottom_rule_sp: 0,
            });
        }
    }

    fn table_cell_begin(&mut self, tbl_id: HandleId, colspan: u16, align: u8) {
        if let Some(tbl) = self.tables.get_mut(&tbl_id)
            && let Some(row) = tbl.rows.last_mut()
        {
            row.cells.push(CapturedTableCell {
                colspan: colspan.max(1),
                align: CellAlign::from_u8(align),
                block_handles: Vec::new(),
            });
        }
    }

    fn table_cell_add_block(&mut self, tbl_id: HandleId, anchor_kind: u8, handle_id: HandleId) {
        self.owned_by_parent.insert((anchor_kind, handle_id));
        if let Some(tbl) = self.tables.get_mut(&tbl_id)
            && let Some(row) = tbl.rows.last_mut()
            && let Some(cell) = row.cells.last_mut()
        {
            cell.block_handles.push((anchor_kind, handle_id));
        }
    }

    fn register_image(
        &mut self,
        path: &str,
        img_type: u8,
        page_num: i32,
        width_sp: i32,
        height_sp: i32,
    ) -> HandleId {
        let id = self.alloc_id();
        self.images.insert(
            id,
            CapturedImage {
                id,
                path: path.trim().to_owned(),
                img_type,
                page_num: page_num.max(1),
                width_sp,
                height_sp,
            },
        );
        id
    }

    fn register_footnote(&mut self, par_ids: Vec<HandleId>, custom_mark: bool) -> HandleId {
        let id = self.alloc_id();
        for &pid in &par_ids {
            self.owned_by_parent.insert((ANCHOR_PAR, pid));
        }
        self.footnotes.insert(
            id,
            CapturedFootnote {
                id,
                par_ids,
                custom_mark,
            },
        );
        id
    }

    fn shipout_push_dest(&mut self, name: &str) {
        let trimmed = name.trim();
        if !trimmed.is_empty() && !self.pending_shipout_dests.iter().any(|d| d == trimmed) {
            self.pending_shipout_dests.push(trimmed.to_owned());
        }
    }

    fn shipout_commit_anchor(&mut self, anchor_kind: u8, handle_id: HandleId) {
        if anchor_kind == ANCHOR_DISPLAY_MATH_END {
            self.shipout_skip_math_depth = self.shipout_skip_math_depth.saturating_sub(1);
            return;
        }
        if self.shipout_skip_math_depth > 0 {
            return;
        }
        if anchor_kind == ANCHOR_TABLE_END {
            self.shipout_skip_table_depth = self.shipout_skip_table_depth.saturating_sub(1);
            return;
        }
        if anchor_kind == ANCHOR_TABLE_START {
            if self.shipout_skip_table_depth > 0 {
                self.shipout_skip_table_depth += 1;
                return;
            }
            self.shipout_skip_table_depth += 1;
            if self.owned_by_parent.contains(&(ANCHOR_TABLE_START, handle_id)) {
                return;
            }
            if self.committed_set.insert((ANCHOR_TABLE_START, handle_id)) {
                self.committed.push(CommittedBlock::Table(handle_id));
            }
            return;
        }

        if self.shipout_skip_table_depth > 0 {
            return;
        }

        if self.owned_by_parent.contains(&(anchor_kind, handle_id)) {
            return;
        }

        match anchor_kind {
            ANCHOR_PAR if self.committed_set.insert((ANCHOR_PAR, handle_id)) => {
                // Attach any pending vertical-mode hyperref destinations to this paragraph.
                if !self.pending_shipout_dests.is_empty()
                    && let Some(par) = self.paragraphs.get_mut(&handle_id)
                {
                    for d in self.pending_shipout_dests.drain(..) {
                        if !par.bookmarks.iter().any(|b| b == &d) {
                            par.bookmarks.push(d);
                        }
                    }
                    // Re-run role check in case a section/subsection dest arrived from vlist.
                    promote_role_from_bookmarks(par);
                }

                // Route NeurIPS `@noticebox` float notices (`Preprint.`, `Preprint. Under review.`,
                // `39th Conference on Neural Information Processing Systems...`) into custom-mark
                // Page 1 Word footnotes so they never interrupt Section 1 Introduction mid-body.
                let is_noticebox_par = self.paragraphs.get(&handle_id).is_some_and(|par| {
                    if par.bookmarks.iter().any(|b| b.starts_with("noticebox"))
                        || par.env_name.to_ascii_lowercase().contains("notice")
                    {
                        return true;
                    }
                    let pt = par.plain_text();
                    let t = pt.trim();
                    let max_hp = par
                        .inlines
                        .iter()
                        .filter_map(|n| match n {
                            InlineNode::Text { style, .. } => style.font_size_half_pt,
                            _ => None,
                        })
                        .max()
                        .unwrap_or(20);
                    par.role == BlockRole::Paragraph
                        && max_hp <= 18
                        && (matches!(
                            t,
                            "Preprint." | "Preprint. Under review." | "Under review."
                        ) || (t.len() <= 120
                            && t.contains("Conference on Neural Information Processing Systems")))
                });
                if is_noticebox_par {
                    let fn_id = self.register_footnote(vec![handle_id], true);
                    if self.committed_set.insert((ANCHOR_FOOTNOTE, fn_id)) {
                        self.committed.push(CommittedBlock::VmodeFootnote(fn_id));
                    }
                    return;
                }

                // Promote the very first visible text paragraph to `Title` when it uses display or bold
                // title typography (>= 13pt, or >= 11.5pt all-bold like `revtex4-2`) without a
                // numbered section/chapter bookmark, so two-column front-matter spans full width cleanly.
                // Ignore leading logo/banner images and vmode footnotes before the title.
                let has_prior_visible = self.committed.iter().any(|b| match b {
                    CommittedBlock::Paragraph(pid) => self.paragraphs.get(pid).is_some_and(|p| {
                        !p.is_effectively_empty()
                            && !p
                                .inlines
                                .iter()
                                .all(|n| matches!(n, InlineNode::Image { .. }))
                    }),
                    CommittedBlock::Image(_) | CommittedBlock::VmodeFootnote(_) => false,
                    _ => true,
                });
                if !has_prior_visible
                    && let Some(par) = self.paragraphs.get_mut(&handle_id)
                    && matches!(
                        par.role,
                        BlockRole::Paragraph | BlockRole::Heading(1) | BlockRole::Heading(2)
                    )
                    && !par.bookmarks.iter().any(|b| {
                        (b.starts_with("section.") && !b.starts_with("section*."))
                            || (b.starts_with("chapter.") && !b.starts_with("chapter*."))
                            || b.starts_with("subsection.")
                    })
                {
                    let max_hp = par
                        .inlines
                        .iter()
                        .filter_map(|n| match n {
                            InlineNode::Text { style, .. } => style.font_size_half_pt,
                            _ => None,
                        })
                        .max()
                        .unwrap_or(0);
                    let all_text_bold = par.inlines.iter().any(|n| {
                        matches!(n, InlineNode::Text { style, text } if style.bold && !text.trim().is_empty())
                    }) && par.inlines.iter().all(|n| match n {
                        InlineNode::Text { style, text } => style.bold || text.trim().is_empty(),
                        InlineNode::Math { .. } => true,
                        _ => false,
                    });
                    let pt = par.plain_text();
                    let t = pt.trim();
                    let starts_sec_num = t.chars().next().is_some_and(|c| c.is_ascii_digit());
                    if !t.is_empty()
                        && t.chars().count() <= 240
                        && !starts_sec_num
                        && (matches!(par.role, BlockRole::Heading(1) | BlockRole::Heading(2))
                            || max_hp >= 26
                            || (all_text_bold && max_hp >= 23))
                    {
                        par.role = BlockRole::Title;
                    }
                }

                // Continuation line of a multi-line `\title{Line 1 \\ Line 2}` (e.g. acmart, revtex4,
                // icml `\icmltitle`, or `{\large ...}` subtitle lines): keep styled as `Title`
                // rather than demoting line 2/3 to left-aligned Heading1/Heading2/Paragraph.
                let prev_is_title = self
                    .committed
                    .iter()
                    .rev()
                    .find_map(|b| match b {
                        CommittedBlock::Paragraph(pid) => self
                            .paragraphs
                            .get(pid)
                            .filter(|p| !p.is_effectively_empty())
                            .map(|p| p.role == BlockRole::Title),
                        CommittedBlock::VmodeFootnote(_) => None,
                        _ => Some(false),
                    })
                    .unwrap_or(false);
                if prev_is_title
                    && let Some(par) = self.paragraphs.get_mut(&handle_id)
                    && !par.bookmarks.iter().any(|b| {
                        b.starts_with("section.")
                            || b.starts_with("chapter.")
                            || b.starts_with("subsection.")
                    })
                {
                    let max_hp = par
                        .inlines
                        .iter()
                        .filter_map(|n| match n {
                            InlineNode::Text { style, .. } => style.font_size_half_pt,
                            _ => None,
                        })
                        .max()
                        .unwrap_or(0);
                    let is_title_cont = matches!(par.role, BlockRole::Heading(1) | BlockRole::Heading(2))
                        || (par.role == BlockRole::Paragraph && max_hp >= 26);
                    let pt = par.plain_text();
                    let t = pt.trim();
                    let starts_sec_num = t
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_digit())
                        || t.starts_with("I.")
                        || t.starts_with("I ");
                    if is_title_cont && !t.is_empty() && t.chars().count() <= 180 && !starts_sec_num {
                        par.role = BlockRole::Title;
                    }
                }

                // Deduplicate adjacent identical caption paragraphs (e.g. IEEEtran / \@makecaption fallback).
                let is_dup_caption = if let Some(CommittedBlock::Paragraph(prev_id)) = self.committed.last()
                    && let (Some(prev_par), Some(cur_par)) =
                        (self.paragraphs.get(prev_id), self.paragraphs.get(&handle_id))
                    && (prev_par.role == BlockRole::Caption || cur_par.role == BlockRole::Caption)
                {
                    let a = prev_par.plain_text();
                    let b = cur_par.plain_text();
                    let at = a.trim();
                    let bt = b.trim();
                    !at.is_empty() && at == bt
                } else {
                    false
                };

                if !is_dup_caption {
                    self.committed.push(CommittedBlock::Paragraph(handle_id));
                }
            }
            ANCHOR_MATH => {
                if let Some(m) = self.maths.get(&handle_id)
                    && m.is_display
                {
                    self.shipout_skip_math_depth += 1;
                    if self.committed_set.insert((ANCHOR_MATH, handle_id)) {
                        self.committed.push(CommittedBlock::DisplayMath {
                            math_id: handle_id,
                            eqno: m.eqno.clone(),
                        });
                    }
                }
            }
            ANCHOR_IMAGE if self.committed_set.insert((ANCHOR_IMAGE, handle_id)) => {
                self.committed.push(CommittedBlock::Image(handle_id));
            }
            ANCHOR_FOOTNOTE if self.committed_set.insert((ANCHOR_FOOTNOTE, handle_id)) => {
                self.committed.push(CommittedBlock::VmodeFootnote(handle_id));
            }
            _ => {}
        }
    }

    fn set_pdf_output_path(&mut self, path: PathBuf) {
        self.pdf_output_path = Some(path);
    }

    fn finalize(&mut self) -> Result<(), DocxError> {
        if self.finalized {
            return Ok(());
        }
        self.finalized = true;

        // Finish any dangling math builders defensively
        let pending_ids: Vec<HandleId> = self.math_builders.keys().copied().collect();
        for id in pending_ids {
            self.math_end(id);
        }

        let arena = DocumentArena {
            paragraphs: std::mem::take(&mut self.paragraphs),
            maths: std::mem::take(&mut self.maths),
            tables: std::mem::take(&mut self.tables),
            images: std::mem::take(&mut self.images),
            footnotes: std::mem::take(&mut self.footnotes),
            committed: std::mem::take(&mut self.committed),
            enable_pdf_raster: self.config.enable_pdf_raster,
            two_column: self.detected_two_column && !self.config.force_single_column,
        };

        write_docx(&self.config.output_path, &arena)?;

        if self.config.docx_only
            && let Some(ref pdf_path) = self.pdf_output_path
            && pdf_path.is_file()
        {
            let _ = fs::remove_file(pdf_path);
        }
        Ok(())
    }
}

fn is_math_align_env(env: &str) -> bool {
    matches!(
        env,
        "align"
            | "align*"
            | "alignat"
            | "alignat*"
            | "flalign"
            | "flalign*"
            | "gather"
            | "gather*"
            | "multline"
            | "multline*"
            | "eqnarray"
            | "eqnarray*"
            | "split"
    )
}

fn classify_block_role(
    env_name: &str,
    macro_chain: &str,
    font_size_sp: i32,
    list_depth: u8,
) -> BlockRole {
    let env = env_name.trim();
    let chain = macro_chain;

    // 1. Explicit macro call-chain detection (highest accuracy)
    if has_macro(chain, "@title")
        || has_macro(chain, "title")
        || has_macro(chain, "icmltitle")
        || has_macro(chain, "@icmltitle")
    {
        return BlockRole::Title;
    }
    if has_macro(chain, "@author")
        || has_macro(chain, "author")
        || has_macro(chain, "icmlauthor")
        || has_macro(chain, "icmlaffiliation")
        || env == "icmlauthorlist"
    {
        return BlockRole::Author;
    }
    if has_macro(chain, "@date") {
        return BlockRole::Date;
    }
    if has_macro(chain, "@maketitle") {
        // Fallback when class expands \@title directly inside \@maketitle
        let pt = font_size_sp / 65536;
        if pt >= 14 {
            return BlockRole::Title;
        }
        return BlockRole::Author;
    }
    if has_macro(chain, "chapter") || has_macro(chain, "@makechapterhead") || has_macro(chain, "@makeschapterhead") {
        return BlockRole::Heading(1);
    }
    if has_macro(chain, "subsubsection") {
        return BlockRole::Heading(3);
    }
    if has_macro(chain, "subsection") {
        return BlockRole::Heading(2);
    }
    if has_macro(chain, "section") {
        return BlockRole::Heading(1);
    }
    if has_macro(chain, "paragraph") || has_macro(chain, "subparagraph") {
        return BlockRole::Heading(4);
    }
    if has_macro(chain, "@sect") || has_macro(chain, "@ssect") || has_macro(chain, "@xsect") {
        let pt = font_size_sp / 65536;
        if pt >= 14 {
            return BlockRole::Heading(1);
        } else if pt >= 12 {
            return BlockRole::Heading(2);
        } else {
            return BlockRole::Heading(3);
        }
    }
    if has_macro(chain, "@makecaption") || has_macro(chain, "@caption") || has_macro(chain, "caption") {
        return BlockRole::Caption;
    }

    // 2. Environment-based detection
    match env {
        "abstract" => BlockRole::AbstractBody,
        "itemize" => BlockRole::ListItem {
            ordered: false,
            level: list_depth.saturating_sub(1),
        },
        "enumerate" => BlockRole::ListItem {
            ordered: true,
            level: list_depth.saturating_sub(1),
        },
        "quote" | "quotation" => BlockRole::Quote,
        "verbatim" | "verbatim*" | "Verbatim" | "lstlisting" | "minted" | "alltt" => {
            BlockRole::CodeBlock
        }
        "thebibliography" => BlockRole::BibliographyItem,
        "figure" | "figure*" | "table" | "table*" => {
            if has_macro(chain, "caption") {
                BlockRole::Caption
            } else {
                BlockRole::Paragraph
            }
        }
        _ => BlockRole::Paragraph,
    }
}

fn has_macro(chain: &str, name: &str) -> bool {
    chain.split('|').any(|m| m == name || m.trim_end_matches('*') == name)
}

fn is_display_math_env(env: &str) -> bool {
    is_math_align_env(env)
        || matches!(
            env,
            "equation" | "equation*" | "displaymath" | "math"
        )
}

fn refine_paragraph_post_capture(par: &mut CapturedParagraph, first_is_math_bullet: bool) {
    // Trim leading/trailing whitespace in text runs (preserve leading indentation in CodeBlock)
    if par.role != BlockRole::CodeBlock
        && let Some(InlineNode::Text { text, .. }) = par.inlines.first_mut()
    {
        let trimmed = text.trim_start().to_owned();
        *text = trimmed;
    }
    if let Some(InlineNode::Text { text, .. }) = par.inlines.last_mut() {
        let trimmed = text.trim_end().to_owned();
        *text = trimmed;
    }

    // Convert shifted inline TeX hboxes (`\raise`/`\lower`, e.g. LaTeX2e 2026+ non-math
    // `\textsuperscript`/`\textsubscript` and `\raisebox`) into native Word superscript/subscript
    // runs before footnote-mark deduplication so LaTeX2e 2026+ `\@makefnmark` is also handled.
    resolve_box_scripts(par);

    // Remove redundant LaTeX superscript footnote mark (e.g. Hfootnote_1 or REVTeX
    // `figure.5.footnote.3` link, bare superscript math, or LaTeX2e 2026+ text-mode
    // `\textsuperscript` mark) immediately preceding a native Word FootnoteRef.
    let mut cleaned = Vec::with_capacity(par.inlines.len());
    for node in par.inlines.drain(..) {
        if matches!(node, InlineNode::FootnoteRef { .. }) {
            let drop_prev = match cleaned.last() {
                Some(InlineNode::Hyperlink {
                    target: LinkTarget::Internal(anchor),
                    ..
                }) => anchor.to_ascii_lowercase().contains("footnote"),
                Some(InlineNode::Math { .. }) => true,
                Some(InlineNode::Text { text, style })
                    if style.superscript && text.trim().chars().count() <= 4 =>
                {
                    true
                }
                _ => false,
            };
            if drop_prev {
                cleaned.pop();
            }
        }
        cleaned.push(node);
    }
    par.inlines = cleaned;

    // Infer headings / abstract title / captions when hyperref or custom classes
    // pop \@sect before endgraf().
    promote_role_from_bookmarks(par);
    if par.role == BlockRole::Paragraph && !par.is_restricted_cell {
        let plain = par.plain_text();
        let trimmed = plain.trim();
        let all_bold = !par.inlines.is_empty()
            && par.inlines.iter().all(|n| match n {
                InlineNode::Text { style, text } => style.bold || text.trim().is_empty(),
                _ => false,
            });
        let max_half_pt = par
            .inlines
            .iter()
            .filter_map(|n| match n {
                InlineNode::Text { style, .. } => style.font_size_half_pt,
                _ => None,
            })
            .max()
            .unwrap_or(20);
        if all_bold && (trimmed.eq_ignore_ascii_case("abstract") || trimmed == "摘要" || trimmed == "摘 要") {
            par.role = BlockRole::AbstractTitle;
        } else if all_bold && trimmed.chars().count() <= 80 {
            if max_half_pt >= 28 {
                par.role = BlockRole::Heading(1);
            } else if max_half_pt >= 23 {
                par.role = BlockRole::Heading(2);
            }
        } else if trimmed.starts_with("Figure ")
            || trimmed.starts_with("Table ")
            || trimmed.starts_with("图 ")
            || trimmed.starts_with("表 ")
        {
            par.role = BlockRole::Caption;
        }
    }

    // Detect "Abstract" / "摘要" heading emitted by standard `article.cls` inside `abstract` env
    if par.role == BlockRole::AbstractBody {
        let plain = par.plain_text();
        let t = plain.trim();
        if t.eq_ignore_ascii_case("abstract") || t == "摘要" || t == "摘 要" {
            par.role = BlockRole::AbstractTitle;
        }
    }

    // Promote "References" / "Bibliography" / "参考文献" heading inside `thebibliography`
    if par.role == BlockRole::BibliographyItem {
        let plain = par.plain_text();
        let t = plain.trim();
        if t.eq_ignore_ascii_case("references")
            || t.eq_ignore_ascii_case("bibliography")
            || t == "参考文献"
        {
            par.role = BlockRole::Heading(1);
        }
    }

    // Recover list items whose paragraph was closed by `\[` / `\begin{equation}` / `\begin{align}`,
    // which temporarily overwrote `\@currenvir` to the display math env before `linebreak()` ran.
    let is_section_bookmark = par.bookmarks.iter().any(|b| {
        b.starts_with("chapter.")
            || b.starts_with("section.")
            || b.starts_with("subsection.")
            || b.starts_with("subsubsection.")
    });
    if par.role == BlockRole::Paragraph
        && !par.is_restricted_cell
        && !is_section_bookmark
        && par.list_depth > 0
        && is_display_math_env(&par.env_name)
    {
        let level = par.list_depth.saturating_sub(1);
        if first_is_math_bullet {
            par.role = BlockRole::ListItem {
                ordered: false,
                level,
            };
        } else if let Some(InlineNode::Text { text, .. }) = par.inlines.first() {
            let trimmed = text.trim_start();
            if strip_leading_enum_label(trimmed).is_some() {
                par.role = BlockRole::ListItem {
                    ordered: true,
                    level,
                };
            } else if trimmed.starts_with(['•', '◦', '▪', '‣']) {
                par.role = BlockRole::ListItem {
                    ordered: false,
                    level,
                };
            }
        }
    }

    // Strip leading TeX bullet/number marker inside `itemize`/`enumerate` so Word's
    // native `<w:numPr>` doesn't double-render bullets/numbers. Also demote ordered-list
    // continuation paragraphs (e.g. prose resuming after display math inside an `\item`)
    // that have no leading enum marker or `Item.` bookmark so they don't spawn a bogus number.
    if let BlockRole::ListItem { ordered, level } = par.role {
        if !ordered {
            let mut stripped_bullet = false;
            if let Some(InlineNode::Text { text, .. }) = par.inlines.first_mut() {
                let before_len = text.len();
                let trimmed = text
                    .trim_start_matches(['•', '–', '-', '*', '◦', '▪', '‣', '·', ' '])
                    .to_owned();
                if trimmed.len() < before_len
                    && text
                        .trim_start()
                        .starts_with(['•', '–', '-', '*', '◦', '▪', '‣', '·'])
                {
                    stripped_bullet = true;
                }
                *text = trimmed;
            }
            let has_item_bookmark = par.bookmarks.iter().any(|b| b.starts_with("Item."));
            if !first_is_math_bullet && !stripped_bullet && !has_item_bookmark {
                let starts_lower_cont = match par.inlines.first() {
                    Some(InlineNode::Text { text, .. }) => text
                        .trim_start()
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_lowercase() || matches!(c, ',' | ';' | ')')),
                    _ => false,
                };
                if starts_lower_cont {
                    par.role = BlockRole::ListContinuation { level };
                }
            }
        } else {
            let mut stripped_label = false;
            if let Some(InlineNode::Text { text, .. }) = par.inlines.first_mut()
                && let Some(rest) = strip_leading_enum_label(text)
            {
                *text = rest.to_owned();
                stripped_label = true;
            }
            let has_item_bookmark = par.bookmarks.iter().any(|b| b.starts_with("Item."));
            let starts_with_text = matches!(par.inlines.first(), Some(InlineNode::Text { .. }));
            if !stripped_label && !has_item_bookmark && starts_with_text {
                par.role = BlockRole::ListContinuation { level };
            }
        }
    }

    // Remove empty leading/trailing text nodes after cleanup
    par.inlines.retain(|n| match n {
        InlineNode::Text { text, .. } => !text.is_empty(),
        _ => true,
    });
}

fn collect_unshifted_font_counts(nodes: &[InlineNode], counts: &mut HashMap<u32, usize>) {
    for node in nodes {
        match node {
            InlineNode::Text { text, style } if style.vshift_sp == 0 => {
                let n = text.chars().filter(|c| !c.is_whitespace()).count();
                if n > 0
                    && let Some(hp) = style.font_size_half_pt
                {
                    *counts.entry(hp).or_insert(0) += n;
                }
            }
            InlineNode::Hyperlink { children, .. } => {
                collect_unshifted_font_counts(children, counts);
            }
            _ => {}
        }
    }
}

fn apply_box_scripts_to_inlines(
    nodes: &mut Vec<InlineNode>,
    base_hp: u32,
    base_sp: i32,
    is_restricted_cell: bool,
) {
    let restored_base_hp = if !(18..=22).contains(&base_hp) {
        Some(base_hp)
    } else {
        None
    };

    for node in nodes.iter_mut() {
        match node {
            InlineNode::Text { text, style } => {
                let vshift = style.vshift_sp;
                style.vshift_sp = 0;
                if vshift == 0 {
                    continue;
                }
                let run_hp = style.font_size_half_pt.unwrap_or(base_hp);
                let smaller = run_hp < base_hp || base_hp <= 12;
                let trimmed_chars = text.trim().chars().count();
                if vshift < 0 {
                    let lift = vshift.saturating_neg();
                    let in_range = lift >= 65536 && lift <= (base_sp * 6) / 5;
                    let short_raised_marker = !is_restricted_cell
                        && trimmed_chars > 0
                        && trimmed_chars <= 8
                        && lift >= base_sp / 5
                        && lift <= (base_sp * 3) / 4;
                    if in_range && (smaller || short_raised_marker) {
                        style.superscript = true;
                        style.subscript = false;
                        // Avoid Word double-shrinking TeX's already-reduced \sf@size.
                        style.font_size_half_pt = restored_base_hp;
                    }
                } else {
                    let drop = vshift;
                    let in_range = drop >= 52428 && drop <= (base_sp * 4) / 5;
                    // Require smaller font size for lowered boxes so \TeX (\lower.5ex\hbox{E})
                    // and full-size table \raisebox{-1.5ex}{Header} stay on the baseline.
                    if in_range && smaller {
                        style.subscript = true;
                        style.superscript = false;
                        style.font_size_half_pt = restored_base_hp;
                    }
                }
            }
            InlineNode::Math {
                is_display,
                vshift_sp,
                ..
            } => {
                let vshift = *vshift_sp;
                if *is_display || vshift == 0 {
                    *vshift_sp = 0;
                } else if vshift < 0 {
                    let lift = vshift.saturating_neg();
                    if !(lift >= 65536 && lift <= (base_sp * 6) / 5) {
                        *vshift_sp = 0;
                    }
                } else if !(vshift >= 52428 && vshift <= (base_sp * 4) / 5) {
                    *vshift_sp = 0;
                }
            }
            InlineNode::Hyperlink { children, .. } => {
                apply_box_scripts_to_inlines(children, base_hp, base_sp, is_restricted_cell);
            }
            _ => {}
        }
    }

    // Re-coalesce adjacent text runs whose styles became identical after clearing vshift_sp
    // (e.g. `\TeX` after `E` stays unshifted, or adjacent superscript runs).
    let mut merged: Vec<InlineNode> = Vec::with_capacity(nodes.len());
    for node in nodes.drain(..) {
        if let InlineNode::Text { text, style } = node {
            if let Some(InlineNode::Text {
                text: prev_text,
                style: prev_style,
            }) = merged.last_mut()
                && prev_style == &style
            {
                prev_text.push_str(&text);
                continue;
            }
            merged.push(InlineNode::Text { text, style });
        } else {
            merged.push(node);
        }
    }
    *nodes = merged;
}

fn resolve_box_scripts(par: &mut CapturedParagraph) {
    let mut counts: HashMap<u32, usize> = HashMap::new();
    collect_unshifted_font_counts(&par.inlines, &mut counts);
    let fallback_hp = if par.font_size_sp > 0 {
        (((par.font_size_sp as i64) * 2 + 32768) / 65536).clamp(10, 144) as u32
    } else {
        20
    };
    let base_hp = counts
        .into_iter()
        .max_by_key(|&(hp, cnt)| (cnt, hp))
        .map(|(hp, _)| hp)
        .unwrap_or(fallback_hp);
    let base_sp = (base_hp as i32) * 32768;
    let is_restricted = par.is_restricted_cell;
    apply_box_scripts_to_inlines(&mut par.inlines, base_hp, base_sp, is_restricted);
}

fn promote_role_from_bookmarks(par: &mut CapturedParagraph) {
    if par.role == BlockRole::Paragraph && !par.is_restricted_cell {
        // Avoid promoting long run-in subsection paragraphs (e.g. `amsart` `\subsection`)
        // into full bold Heading blocks.
        if par.plain_text().trim().chars().count() > 140 {
            return;
        }
        for bm in &par.bookmarks {
            if bm.starts_with("chapter.") {
                par.role = BlockRole::Heading(1);
                break;
            } else if bm.starts_with("subsubsection.") {
                par.role = BlockRole::Heading(3);
                break;
            } else if bm.starts_with("subsection.") {
                par.role = BlockRole::Heading(2);
                break;
            } else if bm.starts_with("section.") {
                par.role = BlockRole::Heading(1);
                break;
            }
        }
    }
}

fn is_enum_token(tok: &str) -> bool {
    if tok.is_empty() || tok.len() > 4 {
        return false;
    }
    if tok.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    if tok.len() == 1 && tok.as_bytes()[0].is_ascii_alphabetic() {
        return true;
    }
    matches!(
        tok.to_ascii_lowercase().as_str(),
        "i" | "ii" | "iii" | "iv" | "v" | "vi" | "vii" | "viii" | "ix" | "x" | "xi" | "xii"
    )
}

fn strip_leading_enum_label(s: &str) -> Option<&str> {
    let trimmed = s.trim_start();
    // Matches "(a) ", "(1) ", "[1] ", "1. ", "1) ", "ii. ", "a) ", "A. "
    for (open, close) in [('(', ')'), ('[', ']')] {
        if let Some(rest) = trimmed.strip_prefix(open)
            && let Some(idx) = rest.find(close)
            && is_enum_token(&rest[..idx])
        {
            let after = &rest[idx + 1..];
            if after.is_empty() || after.starts_with(char::is_whitespace) {
                return Some(after.trim_start());
            }
        }
    }
    if let Some(idx) = trimmed.find(['.', ')'])
        && is_enum_token(&trimmed[..idx])
    {
        let after = &trimmed[idx + 1..];
        if after.is_empty() || after.starts_with(char::is_whitespace) {
            return Some(after.trim_start());
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Public global API called by CLI (`hjfy-pdflatex`) and FFI (`hjfy-cjk-ffi`)
// ---------------------------------------------------------------------------

pub fn enable_docx(config: DocxConfig) {
    if let Some(mutex) = COLLECTOR.get() {
        if let Ok(mut guard) = mutex.lock() {
            guard.reset(config);
        }
    } else {
        let _ = COLLECTOR.set(Mutex::new(DocxCollector::new(config)));
    }
    DOCX_ENABLED.store(true, Ordering::Relaxed);
}

#[inline]
pub fn is_docx_enabled() -> bool {
    DOCX_ENABLED.load(Ordering::Relaxed)
}

#[allow(clippy::too_many_arguments)]
pub fn begin_par(
    env_name: &str,
    macro_chain: &str,
    font_size_sp: i32,
    list_depth: u8,
    is_restricted_cell: bool,
    align: u8,
) -> HandleId {
    if !is_docx_enabled() {
        return 0;
    }
    COLLECTOR
        .get()
        .and_then(|m| m.lock().ok())
        .map(|mut g| {
            g.begin_par(
                env_name,
                macro_chain,
                font_size_sp,
                list_depth,
                is_restricted_cell,
                align,
            )
        })
        .unwrap_or(0)
}

#[allow(clippy::too_many_arguments)]
pub fn par_push_char(
    par_id: HandleId,
    cp: u32,
    is_cjk: bool,
    tex_font_name: &str,
    nfss_fam: &str,
    nfss_ser: &str,
    nfss_shp: &str,
    font_size_sp: i32,
    vshift_sp: i32,
) {
    if !is_docx_enabled() || par_id == 0 {
        return;
    }
    if let Some(m) = COLLECTOR.get()
        && let Ok(mut g) = m.lock()
    {
        g.par_push_char(
            par_id,
            cp,
            is_cjk,
            tex_font_name,
            nfss_fam,
            nfss_ser,
            nfss_shp,
            font_size_sp,
            vshift_sp,
        );
    }
}

pub fn par_push_space(par_id: HandleId) {
    if !is_docx_enabled() || par_id == 0 {
        return;
    }
    if let Some(m) = COLLECTOR.get()
        && let Ok(mut g) = m.lock()
    {
        g.par_push_space(par_id);
    }
}

pub fn par_push_math_ref(
    par_id: HandleId,
    math_id: HandleId,
    is_display: bool,
    vshift_sp: i32,
) {
    if !is_docx_enabled() || par_id == 0 || math_id == 0 {
        return;
    }
    if let Some(m) = COLLECTOR.get()
        && let Ok(mut g) = m.lock()
    {
        g.par_push_math_ref(par_id, math_id, is_display, vshift_sp);
    }
}

pub fn par_push_image_ref(par_id: HandleId, image_id: HandleId) {
    if !is_docx_enabled() || par_id == 0 || image_id == 0 {
        return;
    }
    if let Some(m) = COLLECTOR.get()
        && let Ok(mut g) = m.lock()
    {
        g.par_push_image_ref(par_id, image_id);
    }
}

pub fn par_push_footnote_ref(par_id: HandleId, footnote_id: HandleId) {
    if !is_docx_enabled() || par_id == 0 || footnote_id == 0 {
        return;
    }
    if let Some(m) = COLLECTOR.get()
        && let Ok(mut g) = m.lock()
    {
        g.par_push_footnote_ref(par_id, footnote_id);
    }
}

pub fn par_push_link_start(par_id: HandleId, target: &str, is_external: bool) {
    if !is_docx_enabled() || par_id == 0 {
        return;
    }
    if let Some(m) = COLLECTOR.get()
        && let Ok(mut g) = m.lock()
    {
        g.par_push_link_start(par_id, target, is_external);
    }
}

pub fn par_push_link_end(par_id: HandleId) {
    if !is_docx_enabled() || par_id == 0 {
        return;
    }
    if let Some(m) = COLLECTOR.get()
        && let Ok(mut g) = m.lock()
    {
        g.par_push_link_end(par_id);
    }
}

pub fn par_push_dest(par_id: HandleId, name: &str) {
    if !is_docx_enabled() || par_id == 0 {
        return;
    }
    if let Some(m) = COLLECTOR.get()
        && let Ok(mut g) = m.lock()
    {
        g.par_push_dest(par_id, name);
    }
}

pub fn end_par(par_id: HandleId) {
    if !is_docx_enabled() || par_id == 0 {
        return;
    }
    if let Some(m) = COLLECTOR.get()
        && let Ok(mut g) = m.lock()
    {
        g.end_par(par_id);
    }
}

pub fn math_begin(is_display: bool) -> HandleId {
    if !is_docx_enabled() {
        return 0;
    }
    COLLECTOR
        .get()
        .and_then(|m| m.lock().ok())
        .map(|mut g| g.math_begin(is_display))
        .unwrap_or(0)
}

pub fn math_push_op(math_id: HandleId, tag: u8, a: u32, b: u32, s: &str) {
    if !is_docx_enabled() || math_id == 0 {
        return;
    }
    if let Some(m) = COLLECTOR.get()
        && let Ok(mut g) = m.lock()
    {
        g.math_push_op(math_id, tag, a, b, s);
    }
}

pub fn math_end(math_id: HandleId) {
    if !is_docx_enabled() || math_id == 0 {
        return;
    }
    if let Some(m) = COLLECTOR.get()
        && let Ok(mut g) = m.lock()
    {
        g.math_end(math_id);
    }
}

pub fn table_begin(env_name: &str, is_math_align: bool) -> HandleId {
    if !is_docx_enabled() {
        return 0;
    }
    COLLECTOR
        .get()
        .and_then(|m| m.lock().ok())
        .map(|mut g| g.table_begin(env_name, is_math_align))
        .unwrap_or(0)
}

pub fn table_rule(tbl_id: HandleId, height_sp: i32) {
    if !is_docx_enabled() || tbl_id == 0 {
        return;
    }
    if let Some(m) = COLLECTOR.get()
        && let Ok(mut g) = m.lock()
    {
        g.table_rule(tbl_id, height_sp);
    }
}

pub fn table_row_begin(tbl_id: HandleId) {
    if !is_docx_enabled() || tbl_id == 0 {
        return;
    }
    if let Some(m) = COLLECTOR.get()
        && let Ok(mut g) = m.lock()
    {
        g.table_row_begin(tbl_id);
    }
}

pub fn table_cell_begin(tbl_id: HandleId, colspan: u16, align: u8) {
    if !is_docx_enabled() || tbl_id == 0 {
        return;
    }
    if let Some(m) = COLLECTOR.get()
        && let Ok(mut g) = m.lock()
    {
        g.table_cell_begin(tbl_id, colspan, align);
    }
}

pub fn table_cell_add_block(tbl_id: HandleId, anchor_kind: u8, handle_id: HandleId) {
    if !is_docx_enabled() || tbl_id == 0 || handle_id == 0 {
        return;
    }
    if let Some(m) = COLLECTOR.get()
        && let Ok(mut g) = m.lock()
    {
        g.table_cell_add_block(tbl_id, anchor_kind, handle_id);
    }
}

pub fn register_image(
    path: &str,
    img_type: u8,
    page_num: i32,
    width_sp: i32,
    height_sp: i32,
) -> HandleId {
    if !is_docx_enabled() {
        return 0;
    }
    COLLECTOR
        .get()
        .and_then(|m| m.lock().ok())
        .map(|mut g| g.register_image(path, img_type, page_num, width_sp, height_sp))
        .unwrap_or(0)
}

pub fn register_footnote(par_ids: Vec<HandleId>) -> HandleId {
    if !is_docx_enabled() {
        return 0;
    }
    COLLECTOR
        .get()
        .and_then(|m| m.lock().ok())
        .map(|mut g| g.register_footnote(par_ids, false))
        .unwrap_or(0)
}

pub fn register_vmode_footnote(par_ids: Vec<HandleId>) -> HandleId {
    if !is_docx_enabled() {
        return 0;
    }
    COLLECTOR
        .get()
        .and_then(|m| m.lock().ok())
        .map(|mut g| g.register_footnote(par_ids, true))
        .unwrap_or(0)
}

pub fn shipout_commit_anchor(anchor_kind: u8, handle_id: HandleId) {
    if !is_docx_enabled() {
        return;
    }
    if let Some(m) = COLLECTOR.get()
        && let Ok(mut g) = m.lock()
    {
        g.shipout_commit_anchor(anchor_kind, handle_id);
    }
}

pub fn shipout_push_dest(name: &str) {
    if !is_docx_enabled() || name.trim().is_empty() {
        return;
    }
    if let Some(m) = COLLECTOR.get()
        && let Ok(mut g) = m.lock()
    {
        g.shipout_push_dest(name);
    }
}

pub fn set_two_column(is_two_column: bool) {
    if !is_docx_enabled() || !is_two_column {
        return;
    }
    if let Some(m) = COLLECTOR.get()
        && let Ok(mut g) = m.lock()
    {
        g.detected_two_column = true;
    }
}

pub fn notify_pdf_output_path(path: &str) {
    if !is_docx_enabled() || path.trim().is_empty() {
        return;
    }
    if let Some(m) = COLLECTOR.get()
        && let Ok(mut g) = m.lock()
    {
        g.set_pdf_output_path(PathBuf::from(path.trim()));
    }
}

pub fn finalize_docx() -> Result<(), DocxError> {
    if !is_docx_enabled() {
        return Ok(());
    }
    if let Some(m) = COLLECTOR.get()
        && let Ok(mut g) = m.lock()
    {
        return g.finalize();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedups_revtex_footnote_hyperlink_before_native_ref() {
        let mut par = CapturedParagraph::new(
            1,
            BlockRole::Paragraph,
            "document".to_owned(),
            String::new(),
            655360,
            false,
        );
        par.inlines.push(InlineNode::Text {
            text: "skeleton.".to_owned(),
            style: RunStyle::default(),
        });
        par.inlines.push(InlineNode::Hyperlink {
            target: LinkTarget::Internal("equation.2.footnote.1".to_owned()),
            children: vec![InlineNode::Text {
                text: "1".to_owned(),
                style: RunStyle::default(),
            }],
        });
        par.inlines.push(InlineNode::FootnoteRef { footnote_id: 7 });
        refine_paragraph_post_capture(&mut par, false);
        assert_eq!(par.inlines.len(), 2);
        assert!(matches!(par.inlines[1], InlineNode::FootnoteRef { footnote_id: 7 }));
        assert_eq!(strip_leading_enum_label("1) Interleaved"), Some("Interleaved"));
        assert_eq!(strip_leading_enum_label("(a) First"), Some("First"));
        assert_eq!(strip_leading_enum_label("2. Second"), Some("Second"));
        assert_eq!(strip_leading_enum_label("Eq. (1)"), None);
        assert_eq!(strip_leading_enum_label("1.5x faster"), None);

        // Display-math-interrupted `\item` recovers ListItem role and strips `3. `
        let mut interrupted = CapturedParagraph::new(
            2,
            BlockRole::Paragraph,
            "equation*".to_owned(),
            String::new(),
            655360,
            false,
        );
        interrupted.list_depth = 1;
        interrupted.inlines.push(InlineNode::Text {
            text: "3. Permutation:".to_owned(),
            style: RunStyle::default(),
        });
        refine_paragraph_post_capture(&mut interrupted, false);
        assert_eq!(interrupted.role, BlockRole::ListItem { ordered: true, level: 0 });
        assert_eq!(interrupted.plain_text(), "Permutation:");

        // Continuation paragraph after display math inside `enumerate` demotes to ListContinuation
        let mut cont = CapturedParagraph::new(
            3,
            BlockRole::ListItem { ordered: true, level: 0 },
            "enumerate".to_owned(),
            String::new(),
            655360,
            false,
        );
        cont.list_depth = 1;
        cont.inlines.push(InlineNode::Text {
            text: "The arbiter sends the sets.".to_owned(),
            style: RunStyle::default(),
        });
        refine_paragraph_post_capture(&mut cont, false);
        assert_eq!(cont.role, BlockRole::ListContinuation { level: 0 });
    }

    #[test]
    fn resolves_box_shifted_superscript_and_subscript_without_double_shrink() {
        // 1. Author `last first` (12pt) + raised `1` (8pt, -4.35pt): superscript without 8pt double-shrink
        let mut author = CapturedParagraph::new(
            10,
            BlockRole::Author,
            "document".to_owned(),
            "@author".to_owned(),
            12 * 65536,
            false,
        );
        author.inlines.push(InlineNode::Text {
            text: "last first".to_owned(),
            style: RunStyle {
                font_size_half_pt: Some(24),
                ..Default::default()
            },
        });
        author.inlines.push(InlineNode::Text {
            text: "1".to_owned(),
            style: RunStyle {
                font_size_half_pt: Some(16),
                vshift_sp: -285_388,
                ..Default::default()
            },
        });
        refine_paragraph_post_capture(&mut author, false);
        assert_eq!(author.inlines.len(), 2);
        match &author.inlines[1] {
            InlineNode::Text { text, style } => {
                assert_eq!(text, "1");
                assert!(style.superscript);
                assert!(!style.subscript);
                assert_eq!(style.vshift_sp, 0);
                assert_eq!(style.font_size_half_pt, Some(24));
            }
            other => panic!("expected superscript text run, got {other:?}"),
        }

        // 2. Leading affiliation marker `1` (7pt, -3.63pt) before `some institute, china` (10pt)
        let mut affil = CapturedParagraph::new(
            11,
            BlockRole::Author,
            "document".to_owned(),
            "@author".to_owned(),
            10 * 65536,
            false,
        );
        affil.inlines.push(InlineNode::Text {
            text: "1".to_owned(),
            style: RunStyle {
                font_size_half_pt: Some(14),
                vshift_sp: -237_825,
                ..Default::default()
            },
        });
        affil.inlines.push(InlineNode::Text {
            text: "some institute, china".to_owned(),
            style: RunStyle {
                font_size_half_pt: Some(20),
                ..Default::default()
            },
        });
        refine_paragraph_post_capture(&mut affil, false);
        match &affil.inlines[0] {
            InlineNode::Text { text, style } => {
                assert_eq!(text, "1");
                assert!(style.superscript);
                assert_eq!(style.font_size_half_pt, None);
            }
            other => panic!("expected leading superscript run, got {other:?}"),
        }

        // 3. Lowered smaller `2` -> subscript (`H_2O`), while full-size `\TeX` lowered `E` stays baseline
        let mut chem = CapturedParagraph::new(
            12,
            BlockRole::Paragraph,
            "document".to_owned(),
            String::new(),
            10 * 65536,
            false,
        );
        chem.inlines.push(InlineNode::Text {
            text: "H".to_owned(),
            style: RunStyle {
                font_size_half_pt: Some(20),
                ..Default::default()
            },
        });
        chem.inlines.push(InlineNode::Text {
            text: "2".to_owned(),
            style: RunStyle {
                font_size_half_pt: Some(14),
                vshift_sp: 98_304,
                ..Default::default()
            },
        });
        chem.inlines.push(InlineNode::Text {
            text: "O and T".to_owned(),
            style: RunStyle {
                font_size_half_pt: Some(20),
                ..Default::default()
            },
        });
        chem.inlines.push(InlineNode::Text {
            text: "E".to_owned(),
            style: RunStyle {
                font_size_half_pt: Some(20),
                vshift_sp: 141_000,
                ..Default::default()
            },
        });
        chem.inlines.push(InlineNode::Text {
            text: "X".to_owned(),
            style: RunStyle {
                font_size_half_pt: Some(20),
                ..Default::default()
            },
        });
        refine_paragraph_post_capture(&mut chem, false);
        assert_eq!(chem.inlines.len(), 3);
        assert!(matches!(
            &chem.inlines[1],
            InlineNode::Text { text, style } if text == "2" && style.subscript && style.font_size_half_pt.is_none()
        ));
        assert!(matches!(
            &chem.inlines[2],
            InlineNode::Text { text, style } if text == "O and TEX" && !style.subscript
        ));

        // 4. LaTeX2e 2026+ text-mode superscript footnote mark deduplicates before FootnoteRef
        let mut fn_par = CapturedParagraph::new(
            13,
            BlockRole::Paragraph,
            "document".to_owned(),
            String::new(),
            10 * 65536,
            false,
        );
        fn_par.inlines.push(InlineNode::Text {
            text: "word".to_owned(),
            style: RunStyle {
                font_size_half_pt: Some(20),
                ..Default::default()
            },
        });
        fn_par.inlines.push(InlineNode::Text {
            text: "1".to_owned(),
            style: RunStyle {
                font_size_half_pt: Some(14),
                vshift_sp: -237_825,
                ..Default::default()
            },
        });
        fn_par.inlines.push(InlineNode::FootnoteRef { footnote_id: 9 });
        refine_paragraph_post_capture(&mut fn_par, false);
        assert_eq!(fn_par.inlines.len(), 2);
        assert!(matches!(
            fn_par.inlines[1],
            InlineNode::FootnoteRef { footnote_id: 9 }
        ));
    }
}
