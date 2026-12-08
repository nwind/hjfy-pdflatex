//! OOXML (`.docx`) ZIP packager.
//!
//! Emits a standards-compliant ECMA-376 package (`[Content_Types].xml`,
//! `_rels/.rels`, `word/document.xml`, `word/_rels/document.xml.rels`,
//! `word/styles.xml`, `word/numbering.xml`, `word/settings.xml`,
//! optional `word/footnotes.xml`, and `word/media/*`).

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

use zip::CompressionMethod;
use zip::write::SimpleFileOptions;

use crate::ir::{
    ANCHOR_IMAGE, ANCHOR_MATH, ANCHOR_PAR, ANCHOR_TABLE_START, BlockRole, CapturedFootnote,
    CapturedImage, CapturedParagraph, CapturedTable, CellAlign, CommittedBlock, HandleId,
    InlineNode, LinkTarget, ParAlign, RunStyle,
};
use crate::math_noad::CapturedMath;
use crate::media::{MediaFormat, PreparedMedia, is_full_width_image, prepare_media};
use crate::omml::{
    emit_display_omml_paragraph, emit_eqarr_paragraph, emit_inline_omml, push_xml_escaped,
    unwrap_outer_eq_table,
};
use crate::styles::{numbering_xml, settings_xml, styles_xml};

#[derive(Debug, thiserror::Error)]
pub enum DocxError {
    #[error("I/O error writing docx: {0}")]
    Io(#[from] std::io::Error),
    #[error("ZIP packaging error: {0}")]
    Zip(#[from] zip::result::ZipError),
}

/// Complete frozen document snapshot handed to `write_docx`.
#[derive(Default)]
pub struct DocumentArena {
    pub paragraphs: HashMap<HandleId, CapturedParagraph>,
    pub maths: HashMap<HandleId, CapturedMath>,
    pub tables: HashMap<HandleId, CapturedTable>,
    pub images: HashMap<HandleId, CapturedImage>,
    pub footnotes: HashMap<HandleId, CapturedFootnote>,
    pub committed: Vec<CommittedBlock>,
    pub enable_pdf_raster: bool,
    pub two_column: bool,
}

struct RelRegistry {
    next_rel_num: u32,
    next_docpr_id: u32,
    next_bookmark_id: u32,
    next_media_idx: u32,
    next_ordered_num_id: u32,
    /// `(rId, rel_type, target, is_external)`
    rels: Vec<(String, &'static str, String, bool)>,
    /// Embedded media entries `(zip_path, bytes)`
    media_files: Vec<(String, Vec<u8>)>,
    /// Cache from `image_id` -> `(rId, width_emu, height_emu)`
    image_cache: HashMap<HandleId, (String, i64, i64)>,
    /// Used media formats (for `[Content_Types].xml`)
    has_png: bool,
    has_jpeg: bool,
    /// Ordered footnotes committed into `word/footnotes.xml`: `(docx_fn_id, HandleId)`
    committed_footnotes: Vec<(u32, HandleId)>,
    footnote_id_map: HashMap<HandleId, u32>,
}

impl RelRegistry {
    fn new() -> Self {
        Self {
            // rId1=styles, rId2=numbering, rId3=settings, rId4=footnotes (optional)
            next_rel_num: 10,
            next_docpr_id: 1,
            next_bookmark_id: 1,
            next_media_idx: 1,
            next_ordered_num_id: 2,
            rels: Vec::new(),
            media_files: Vec::new(),
            image_cache: HashMap::new(),
            has_png: false,
            has_jpeg: false,
            committed_footnotes: Vec::new(),
            footnote_id_map: HashMap::new(),
        }
    }

    fn alloc_rel_id(&mut self) -> String {
        let id = format!("rId{}", self.next_rel_num);
        self.next_rel_num += 1;
        id
    }

    fn add_hyperlink(&mut self, uri: &str) -> String {
        let rid = self.alloc_rel_id();
        self.rels.push((
            rid.clone(),
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink",
            uri.to_owned(),
            true,
        ));
        rid
    }

    fn ensure_image(
        &mut self,
        img: &CapturedImage,
        enable_pdf_raster: bool,
        two_column: bool,
    ) -> Option<(String, i64, i64)> {
        if let Some(cached) = self.image_cache.get(&img.id) {
            return Some(cached.clone());
        }
        let prepared: PreparedMedia = prepare_media(img, enable_pdf_raster, two_column)?;
        let ext = match prepared.format {
            MediaFormat::Png => {
                self.has_png = true;
                "png"
            }
            MediaFormat::Jpeg => {
                self.has_jpeg = true;
                "jpeg"
            }
        };
        let filename = format!("image{}.{ext}", self.next_media_idx);
        self.next_media_idx += 1;
        let zip_path = format!("word/media/{filename}");
        let rel_target = format!("media/{filename}");
        let rid = self.alloc_rel_id();
        self.rels.push((
            rid.clone(),
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image",
            rel_target,
            false,
        ));
        self.media_files.push((zip_path, prepared.bytes));
        let entry = (rid, prepared.width_emu, prepared.height_emu);
        self.image_cache.insert(img.id, entry.clone());
        Some(entry)
    }

    fn register_footnote(&mut self, fn_handle: HandleId) -> u32 {
        if let Some(&existing) = self.footnote_id_map.get(&fn_handle) {
            return existing;
        }
        let docx_id = (self.committed_footnotes.len() as u32) + 1;
        self.committed_footnotes.push((docx_id, fn_handle));
        self.footnote_id_map.insert(fn_handle, docx_id);
        docx_id
    }
}

/// Writes the full `.docx` archive to `output_path`.
pub fn write_docx(output_path: &Path, arena: &DocumentArena) -> Result<(), DocxError> {
    if let Some(parent) = output_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    let mut rels = RelRegistry::new();
    let document_xml = build_document_xml(arena, &mut rels);
    let has_footnotes = !rels.committed_footnotes.is_empty();
    let mut fn_rels = RelRegistry::new();
    fn_rels.next_media_idx = rels.next_media_idx;
    let footnotes_xml = if has_footnotes {
        Some(build_footnotes_xml(
            arena,
            &rels.committed_footnotes,
            &mut fn_rels,
        ))
    } else {
        None
    };
    if fn_rels.has_png {
        rels.has_png = true;
    }
    if fn_rels.has_jpeg {
        rels.has_jpeg = true;
    }

    let file = File::create(output_path)?;
    let mut zip = zip::ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    zip.start_file("[Content_Types].xml", opts)?;
    zip.write_all(build_content_types_xml(&rels, has_footnotes).as_bytes())?;

    zip.start_file("_rels/.rels", opts)?;
    zip.write_all(root_rels_xml().as_bytes())?;

    zip.start_file("word/document.xml", opts)?;
    zip.write_all(document_xml.as_bytes())?;

    zip.start_file("word/_rels/document.xml.rels", opts)?;
    zip.write_all(build_document_rels_xml(&rels, has_footnotes).as_bytes())?;

    zip.start_file("word/styles.xml", opts)?;
    zip.write_all(styles_xml(arena.two_column).as_bytes())?;

    let ordered_list_count = rels.next_ordered_num_id.saturating_sub(2).max(1);
    zip.start_file("word/numbering.xml", opts)?;
    zip.write_all(numbering_xml(ordered_list_count).as_bytes())?;

    zip.start_file("word/settings.xml", opts)?;
    zip.write_all(settings_xml().as_bytes())?;

    if let Some(fn_xml) = footnotes_xml {
        zip.start_file("word/footnotes.xml", opts)?;
        zip.write_all(fn_xml.as_bytes())?;
        if !fn_rels.rels.is_empty() {
            zip.start_file("word/_rels/footnotes.xml.rels", opts)?;
            zip.write_all(build_part_rels_xml(&fn_rels).as_bytes())?;
        }
    }

    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (zip_path, bytes) in rels.media_files.iter().chain(fn_rels.media_files.iter()) {
        zip.start_file(zip_path, stored)?;
        zip.write_all(bytes)?;
    }

    zip.finish()?;
    Ok(())
}

fn build_document_xml(arena: &DocumentArena, rels: &mut RelRegistry) -> String {
    let mut out = String::with_capacity(32 * 1024);
    out.push_str(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
            xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"
            xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"
            xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
            xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"
            xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture">
<w:body>"#,
    );

    // Filter out effectively-empty blocks before layout-section planning so skipped
    // empty paragraphs never break Title/Author/Figure+Caption adjacency or emit empty sections.
    // Attach vertical-mode footnotes (`\thanks`, `\footnotetext`, `\blfootnote`, AAAI copyright)
    // to the immediately preceding (or first leading) visible paragraph so they render cleanly
    // in the real Word page footer without interrupting Section 1 Introduction mid-column.
    let mut visible_blocks: Vec<&CommittedBlock> = Vec::with_capacity(arena.committed.len());
    let mut attached_vmode_fns: Vec<Vec<HandleId>> = Vec::with_capacity(arena.committed.len());
    let mut last_par_vis_idx: Option<usize> = None;
    let mut pending_leading_vmode_fns: Vec<HandleId> = Vec::new();
    for block in &arena.committed {
        if let CommittedBlock::VmodeFootnote(fn_id) = block {
            if let Some(pi) = last_par_vis_idx {
                attached_vmode_fns[pi].push(*fn_id);
            } else {
                pending_leading_vmode_fns.push(*fn_id);
            }
            continue;
        }
        if is_visible_block(block, arena) {
            let vis_idx = visible_blocks.len();
            visible_blocks.push(block);
            attached_vmode_fns.push(Vec::new());
            if matches!(block, CommittedBlock::Paragraph(_)) {
                last_par_vis_idx = Some(vis_idx);
                if !pending_leading_vmode_fns.is_empty() {
                    attached_vmode_fns[vis_idx].append(&mut pending_leading_vmode_fns);
                }
            }
        }
    }

    // Track whether the current continuous section is 1-col (false) or 2-col (true).
    let mut currently_two_col = !arena.two_column;
    if visible_blocks.is_empty() {
        out.push_str("<w:p/>");
    } else {
        // Assign each visible committed block to 1-column (full width) vs 2-column:
        // - Leading Title / Author / Date + any leading full-width teaser figure & caption -> 1-col
        // - Later full-width figure* (`width > 280pt`) + its immediately following caption -> 1-col
        // - Everything else -> 2-col
        let (block_is_full_width, front_matter_end) =
            compute_full_width_flags(&visible_blocks, arena);
        currently_two_col =
            arena.two_column && !block_is_full_width.first().copied().unwrap_or(false);

        let mut active_ordered_num_ids: [Option<u32>; 4] = [None; 4];
        for (idx, block) in visible_blocks.iter().enumerate() {
            let want_two_col = arena.two_column && !block_is_full_width[idx];
            if arena.two_column && want_two_col != currently_two_col {
                // Close the previous continuous section with its column count.
                emit_continuous_section_break(&mut out, currently_two_col);
                currently_two_col = want_two_col;
            }
            let in_narrow_col = currently_two_col;
            let in_front_matter = idx < front_matter_end;
            match block {
                CommittedBlock::Paragraph(par_id) => {
                    if let Some(par) = arena.paragraphs.get(par_id) {
                        let is_img_only = !par.inlines.is_empty()
                            && par
                                .inlines
                                .iter()
                                .all(|n| matches!(n, InlineNode::Image { .. }));
                        let (ordered_num_id, in_active_list) = match par.role {
                            BlockRole::ListItem {
                                ordered: true,
                                level,
                            } => {
                                let lvl = (level as usize).min(3);
                                for slot in &mut active_ordered_num_ids[lvl + 1..] {
                                    *slot = None;
                                }
                                let id = *active_ordered_num_ids[lvl].get_or_insert_with(|| {
                                    let id = rels.next_ordered_num_id;
                                    rels.next_ordered_num_id += 1;
                                    id
                                });
                                (Some(id), true)
                            }
                            BlockRole::ListItem {
                                ordered: false,
                                level,
                            } => {
                                // Clear ordered lists at this level and deeper, but keep
                                // enclosing outer ordered lists alive across nested itemize.
                                let lvl = (level as usize).min(3);
                                for slot in &mut active_ordered_num_ids[lvl..] {
                                    *slot = None;
                                }
                                (None, true)
                            }
                            BlockRole::ListContinuation { .. } => (
                                None,
                                active_ordered_num_ids.iter().any(Option::is_some),
                            ),
                            BlockRole::Caption => (None, false),
                            _ if is_img_only => (None, false),
                            _ => {
                                active_ordered_num_ids = [None; 4];
                                (None, false)
                            }
                        };
                        emit_paragraph(
                            &mut out,
                            par,
                            arena,
                            rels,
                            None,
                            in_narrow_col,
                            None,
                            ordered_num_id,
                            in_active_list,
                            &attached_vmode_fns[idx],
                        );
                    }
                }
                CommittedBlock::DisplayMath { math_id, eqno } => {
                    if let Some(math) = arena.maths.get(math_id) {
                        let mut m = math.clone();
                        if m.eqno.is_none() && eqno.is_some() {
                            m.eqno = eqno.clone();
                        }
                        emit_display_omml_paragraph(&mut out, &m, in_narrow_col, Some(arena));
                    }
                }
                CommittedBlock::Table(tbl_id) => {
                    if let Some(tbl) = arena.tables.get(tbl_id) {
                        if !tbl.is_math_align {
                            active_ordered_num_ids = [None; 4];
                        }
                        emit_table_or_math_align(
                            &mut out,
                            tbl,
                            arena,
                            rels,
                            in_narrow_col,
                            in_front_matter,
                        );
                    }
                }
                CommittedBlock::Image(img_id) => {
                    if let Some(img) = arena.images.get(img_id) {
                        emit_standalone_image_paragraph(
                            &mut out,
                            img,
                            arena.enable_pdf_raster,
                            in_narrow_col,
                            rels,
                        );
                    }
                }
                CommittedBlock::VmodeFootnote(_) => {}
            }
        }
    }

    if arena.two_column {
        let cols_xml = if currently_two_col {
            r#"<w:cols w:num="2" w:space="380"/>"#
        } else {
            r#"<w:cols w:num="1"/>"#
        };
        out.push_str(
            r#"<w:sectPr>
  <w:type w:val="continuous"/>
  <w:pgSz w:w="11906" w:h="16838"/>
  <w:pgMar w:top="1080" w:right="1080" w:bottom="1080" w:left="1080" w:header="540" w:footer="540" w:gutter="0"/>
  "#,
        );
        out.push_str(cols_xml);
        out.push_str("\n</w:sectPr>\n</w:body>\n</w:document>");
    } else {
        // Standard single-column page margins (1 inch)
        out.push_str(
            r#"<w:sectPr>
  <w:pgSz w:w="11906" w:h="16838"/>
  <w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/>
</w:sectPr>
</w:body>
</w:document>"#,
        );
    }
    out
}

fn emit_continuous_section_break(out: &mut String, prev_was_two_col: bool) {
    out.push_str(
        r#"<w:p><w:pPr><w:spacing w:before="0" w:after="0" w:line="20" w:lineRule="exact"/><w:sectPr><w:type w:val="continuous"/><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1080" w:right="1080" w:bottom="1080" w:left="1080" w:header="540" w:footer="540" w:gutter="0"/>"#,
    );
    if prev_was_two_col {
        out.push_str(r#"<w:cols w:num="2" w:space="380"/>"#);
    } else {
        out.push_str(r#"<w:cols w:num="1"/>"#);
    }
    out.push_str("</w:sectPr></w:pPr></w:p>");
}

fn block_has_full_width_image(block: &CommittedBlock, arena: &DocumentArena) -> bool {
    match block {
        CommittedBlock::Image(id) => arena.images.get(id).is_some_and(is_full_width_image),
        CommittedBlock::Paragraph(pid) => arena.paragraphs.get(pid).is_some_and(|p| {
            p.inlines.iter().any(|inl| match inl {
                InlineNode::Image { image_id } => {
                    arena.images.get(image_id).is_some_and(is_full_width_image)
                }
                _ => false,
            })
        }),
        _ => false,
    }
}

fn is_visible_block(block: &CommittedBlock, arena: &DocumentArena) -> bool {
    match block {
        CommittedBlock::Paragraph(pid) => arena
            .paragraphs
            .get(pid)
            .is_some_and(|p| !p.is_effectively_empty() || !p.bookmarks.is_empty()),
        CommittedBlock::DisplayMath { math_id, .. } => arena
            .maths
            .get(math_id)
            .is_some_and(|m| !m.nodes.is_empty() || m.eqno.is_some()),
        CommittedBlock::Table(tid) => arena.tables.get(tid).is_some_and(|tbl| {
            tbl.rows.iter().any(|r| {
                r.cells.iter().any(|c| {
                    c.block_handles.iter().any(|&(kind, hid)| match kind {
                        ANCHOR_PAR => arena
                            .paragraphs
                            .get(&hid)
                            .is_some_and(|p| !p.is_effectively_empty()),
                        ANCHOR_MATH => arena.maths.get(&hid).is_some_and(|m| !m.nodes.is_empty()),
                        ANCHOR_IMAGE | ANCHOR_TABLE_START => true,
                        _ => false,
                    })
                })
            })
        }),
        CommittedBlock::Image(iid) => arena.images.contains_key(iid),
        CommittedBlock::VmodeFootnote(_) => false,
    }
}

fn is_leading_front_matter_par(par: &CapturedParagraph, saw_title: bool) -> bool {
    if matches!(par.role, BlockRole::Title | BlockRole::Author | BlockRole::Date) {
        return true;
    }
    if !saw_title {
        return false;
    }
    if par.role != BlockRole::Paragraph {
        return false;
    }
    if par.bookmarks.iter().any(|b| {
        b.starts_with("section.")
            || b.starts_with("chapter.")
            || b.starts_with("subsection.")
    }) {
        return false;
    }
    let plain = par.plain_text();
    let t = plain.trim();
    if t.is_empty() {
        // `acmart` typesets `\email{...}` via `url.sty` in math mode (`InlineNode::Math`),
        // so `plain_text()` is empty even though the paragraph is an author email line.
        let has_math_or_link = !par.inlines.is_empty()
            && par.inlines.iter().all(|n| {
                matches!(
                    n,
                    InlineNode::Math { .. } | InlineNode::Hyperlink { .. } | InlineNode::Text { .. }
                )
            });
        return has_math_or_link;
    }
    if t.chars().count() > 260 {
        return false;
    }
    let low = t.to_ascii_lowercase();
    if low.starts_with("abstract")
        || low.starts_with("ccs concepts")
        || low.starts_with("keywords")
        || low.starts_with("acm reference format")
        || low.starts_with("index terms")
        || low.starts_with("proceedings of ")
        || low.starts_with("1 ")
        || low.starts_with("1.")
        || low.starts_with("i.")
    {
        return false;
    }
    // Author/affiliation/email lines after Title in ICML / ACMart / CVPR front-matter
    true
}

fn compute_full_width_flags(
    blocks: &[&CommittedBlock],
    arena: &DocumentArena,
) -> (Vec<bool>, usize) {
    let n = blocks.len();
    let mut full = vec![false; n];

    // 1. Leading Title / Author / Date / front-matter author tables + optional leading logo or teaser figure & caption
    let mut i = 0;
    let mut saw_title = false;
    while i < n && i < 80 {
        let is_leading_logo_before_title = !saw_title
            && match blocks[i] {
                CommittedBlock::Image(_) => true,
                CommittedBlock::Paragraph(pid) => arena.paragraphs.get(pid).is_some_and(|p| {
                    !p.inlines.is_empty()
                        && p.inlines.iter().all(|n| matches!(n, InlineNode::Image { .. }))
                }),
                _ => false,
            }
            && blocks[i + 1..n.min(i + 6)].iter().any(|b| {
                matches!(b, CommittedBlock::Paragraph(pid) if arena.paragraphs.get(pid).is_some_and(|p| p.role == BlockRole::Title))
            });
        let is_small_img_in_title = saw_title
            && !block_has_full_width_image(blocks[i], arena)
            && matches!(blocks[i], CommittedBlock::Paragraph(pid) if arena.paragraphs.get(pid).is_some_and(|p| {
                !p.inlines.is_empty()
                    && p.inlines.iter().all(|n| matches!(n, InlineNode::Image { .. }))
            }))
            && blocks.get(i + 1).is_some_and(|next| match next {
                CommittedBlock::Paragraph(npid) => arena
                    .paragraphs
                    .get(npid)
                    .is_some_and(|p| matches!(p.role, BlockRole::Title | BlockRole::Author)),
                CommittedBlock::Table(ntid) => arena
                    .tables
                    .get(ntid)
                    .is_some_and(|t| is_author_layout_table(t, true)),
                _ => false,
            });
        let is_hdr = if is_leading_logo_before_title || is_small_img_in_title {
            true
        } else {
            match blocks[i] {
                CommittedBlock::Paragraph(pid) => arena.paragraphs.get(pid).is_some_and(|p| {
                    if p.is_effectively_empty() {
                        true
                    } else if p.role == BlockRole::Title {
                        saw_title = true;
                        true
                    } else {
                        is_leading_front_matter_par(p, saw_title)
                    }
                }),
                CommittedBlock::Table(tid) => arena
                    .tables
                    .get(tid)
                    .is_some_and(|t| is_author_layout_table(t, saw_title)),
                _ => false,
            }
        };
        if is_hdr {
            if arena.two_column {
                full[i] = true;
            }
            i += 1;
        } else if i > 0 && block_has_full_width_image(blocks[i], arena) {
            if arena.two_column {
                full[i] = true;
            }
            i += 1;
            if i < n
                && let CommittedBlock::Paragraph(cpid) = blocks[i]
                && arena.paragraphs.get(cpid).is_some_and(|p| p.role == BlockRole::Caption)
            {
                if arena.two_column {
                    full[i] = true;
                }
                i += 1;
            }
            break;
        } else {
            break;
        }
    }
    let front_matter_end = i;
    if !arena.two_column {
        return (full, front_matter_end);
    }

    // 2. Any later full-width figure* (`width > 280pt`) or wide table* (`>= 8` cols) + its Caption
    let mut k = i;
    while k < n {
        if block_has_full_width_image(blocks[k], arena) {
            full[k] = true;
            if k + 1 < n
                && let CommittedBlock::Paragraph(cpid) = blocks[k + 1]
                && arena.paragraphs.get(cpid).is_some_and(|p| p.role == BlockRole::Caption)
            {
                full[k + 1] = true;
                k += 2;
                continue;
            }
        } else if block_is_wide_table(blocks[k], arena) {
            full[k] = true;
            // Table captions typically precede the table in ACM/IEEE/ACL; IEEEtran/ieeeconf
            // splits `TABLE V` and its title text across two consecutive caption paragraphs,
            // so promote up to 2 immediately preceding Caption / `TABLE ...` label blocks.
            let mut back = 1usize;
            while back <= 2 && k >= i + back {
                let prev_idx = k - back;
                let is_tbl_cap = if let CommittedBlock::Paragraph(cpid) = blocks[prev_idx]
                    && let Some(p) = arena.paragraphs.get(cpid)
                {
                    if p.role == BlockRole::Caption {
                        true
                    } else if back == 2 {
                        let pt = p.plain_text();
                        let t = pt.trim();
                        t.len() <= 32
                            && (t.starts_with("TABLE ")
                                || t.starts_with("Table ")
                                || t.starts_with("表"))
                    } else {
                        false
                    }
                } else {
                    false
                };
                if is_tbl_cap {
                    full[prev_idx] = true;
                    back += 1;
                } else {
                    break;
                }
            }
            if k + 1 < n
                && let CommittedBlock::Paragraph(cpid) = blocks[k + 1]
                && arena.paragraphs.get(cpid).is_some_and(|p| p.role == BlockRole::Caption)
            {
                full[k + 1] = true;
                k += 2;
                continue;
            }
        } else if block_is_wide_display_math(blocks[k], arena) {
            full[k] = true;
        }
        k += 1;
    }

    (full, front_matter_end)
}

fn estimate_math_nodes_width(nodes: &[crate::math_noad::MathNode], arena: &DocumentArena, depth: u8) -> usize {
    if depth > 6 {
        return 0;
    }
    let mut w = 0usize;
    for node in nodes {
        match node {
            crate::math_noad::MathNode::Symbol { text, .. } => w += text.chars().count().max(1),
            crate::math_noad::MathNode::Text(t) => w += t.chars().count(),
            crate::math_noad::MathNode::Group(ch)
            | crate::math_noad::MathNode::Bar { base: ch, .. }
            | crate::math_noad::MathNode::GroupChr { base: ch, .. }
            | crate::math_noad::MathNode::Accent { base: ch, .. } => {
                w += estimate_math_nodes_width(ch, arena, depth + 1);
            }
            crate::math_noad::MathNode::Delimiter { body, .. } => {
                w += 2 + estimate_math_nodes_width(body, arena, depth + 1);
            }
            crate::math_noad::MathNode::Scripts { base, sub, sup, .. } => {
                w += estimate_math_nodes_width(std::slice::from_ref(base.as_ref()), arena, depth + 1);
                let sw = sub.as_deref().map_or(0, |s| estimate_math_nodes_width(s, arena, depth + 1));
                let pw = sup.as_deref().map_or(0, |s| estimate_math_nodes_width(s, arena, depth + 1));
                w += sw.max(pw);
            }
            crate::math_noad::MathNode::Fraction { num, den, .. } => {
                let nw = estimate_math_nodes_width(num, arena, depth + 1);
                let dw = estimate_math_nodes_width(den, arena, depth + 1);
                w += nw.max(dw) + 1;
            }
            crate::math_noad::MathNode::Radical { radicand, .. } => {
                w += 2 + estimate_math_nodes_width(radicand, arena, depth + 1);
            }
            crate::math_noad::MathNode::Matrix { rows } => {
                w += rows
                    .iter()
                    .map(|r| {
                        r.iter()
                            .map(|c| estimate_math_nodes_width(c, arena, depth + 1) + 2)
                            .sum::<usize>()
                    })
                    .max()
                    .unwrap_or(0);
            }
            crate::math_noad::MathNode::MathRef(mid) => {
                if let Some(m) = arena.maths.get(mid) {
                    w += estimate_math_nodes_width(&m.nodes, arena, depth + 1);
                }
            }
            crate::math_noad::MathNode::TableRef(tid) => {
                w += estimate_math_table_max_row_width(*tid, arena, depth + 1);
            }
            crate::math_noad::MathNode::RadicalJoin => {}
        }
    }
    w
}

fn estimate_math_table_max_row_width(tid: HandleId, arena: &DocumentArena, depth: u8) -> usize {
    if depth > 6 {
        return 0;
    }
    let Some(tbl) = arena.tables.get(&tid) else {
        return 0;
    };
    tbl.rows
        .iter()
        .map(|row| {
            row.cells
                .iter()
                .map(|cell| {
                    cell.block_handles
                        .iter()
                        .map(|&(k, hid)| match k {
                            ANCHOR_MATH => arena
                                .maths
                                .get(&hid)
                                .map_or(0, |m| estimate_math_nodes_width(&m.nodes, arena, depth + 1)),
                            ANCHOR_TABLE_START if hid != tid => {
                                estimate_math_table_max_row_width(hid, arena, depth + 1)
                            }
                            ANCHOR_PAR => arena.paragraphs.get(&hid).map_or(0, |p| {
                                p.inlines
                                    .iter()
                                    .map(|inl| match inl {
                                        InlineNode::Math { math_id, .. } => arena.maths.get(math_id).map_or(0, |m| {
                                            estimate_math_nodes_width(&m.nodes, arena, depth + 1)
                                        }),
                                        InlineNode::Text { text, .. } => text.trim().chars().count(),
                                        _ => 0,
                                    })
                                    .sum()
                            }),
                            _ => 0,
                        })
                        .sum::<usize>()
                })
                .sum::<usize>()
        })
        .max()
        .unwrap_or(0)
}

fn block_is_wide_display_math(block: &CommittedBlock, arena: &DocumentArena) -> bool {
    match block {
        CommittedBlock::DisplayMath { math_id, eqno } => arena.maths.get(math_id).is_some_and(|m| {
            let unwrapped = if m.eqno.is_none()
                && m.nodes.len() == 1
                && let crate::math_noad::MathNode::TableRef(outer_tid) = m.nodes[0]
            {
                unwrap_outer_eq_table(outer_tid, arena)
            } else {
                None
            };
            let has_eqno = eqno.is_some() || m.eqno.is_some() || unwrapped.is_some();
            let threshold = if has_eqno { 44 } else { 50 };
            let width = if let Some((inner_tid, _)) = unwrapped {
                estimate_math_table_max_row_width(inner_tid, arena, 0)
            } else {
                estimate_math_nodes_width(&m.nodes, arena, 0)
            };
            width >= threshold
        }),
        CommittedBlock::Table(tid) => arena.tables.get(tid).is_some_and(|tbl| {
            tbl.is_math_align && estimate_math_table_max_row_width(*tid, arena, 0) >= 50
        }),
        _ => false,
    }
}

fn block_is_wide_table(block: &CommittedBlock, arena: &DocumentArena) -> bool {
    let CommittedBlock::Table(tid) = block else {
        return false;
    };
    let Some(tbl) = arena.tables.get(tid) else {
        return false;
    };
    if tbl.is_math_align || is_author_layout_table(tbl, false) {
        return false;
    }
    let max_cols = tbl
        .rows
        .iter()
        .map(|r| r.cells.iter().map(|c| c.colspan.max(1) as usize).sum::<usize>())
        .max()
        .unwrap_or(0);
    if max_cols >= 8 {
        return true;
    }
    if max_cols >= 6 {
        let max_row_chars = tbl
            .rows
            .iter()
            .map(|r| {
                r.cells
                    .iter()
                    .map(|c| {
                        c.block_handles
                            .iter()
                            .map(|&(kind, hid)| match kind {
                                ANCHOR_PAR => arena.paragraphs.get(&hid).map_or(0, |p| {
                                    p.inlines
                                        .iter()
                                        .map(|inl| match inl {
                                            InlineNode::Text { text, .. } => text.trim().chars().count(),
                                            InlineNode::Math { math_id, .. } => {
                                                arena.maths.get(math_id).map_or(0, |m| {
                                                    estimate_math_nodes_width(&m.nodes, arena, 0)
                                                })
                                            }
                                            _ => 0,
                                        })
                                        .sum::<usize>()
                                }),
                                ANCHOR_MATH => arena.maths.get(&hid).map_or(0, |m| {
                                    estimate_math_nodes_width(&m.nodes, arena, 0)
                                }),
                                _ => 0,
                            })
                            .sum::<usize>()
                    })
                    .sum::<usize>()
            })
            .max()
            .unwrap_or(0);
        return max_row_chars >= 52;
    }
    false
}

fn is_author_layout_table(tbl: &CapturedTable, in_front_matter: bool) -> bool {
    let has_any_rule = tbl
        .rows
        .iter()
        .any(|r| r.top_rule_sp > 0 || r.bottom_rule_sp > 0);
    if has_any_rule || tbl.is_math_align {
        return false;
    }
    let max_cols = tbl
        .rows
        .iter()
        .map(|r| r.cells.iter().map(|c| c.colspan.max(1) as usize).sum::<usize>())
        .max()
        .unwrap_or(0);
    let env_low = tbl.env_name.to_ascii_lowercase();
    if in_front_matter && max_cols <= 1 && tbl.rows.len() <= 14 {
        return env_low.is_empty()
            || env_low == "document"
            || env_low == "center"
            || env_low == "tabular"
            || env_low.contains("author")
            || env_low.contains("title");
    }
    max_cols <= 1
        && tbl.rows.len() <= 8
        && (env_low.is_empty()
            || env_low == "document"
            || env_low == "center"
            || env_low.contains("author"))
}

fn is_inline_cell_stack_table(tbl: &CapturedTable) -> bool {
    let has_any_rule = tbl
        .rows
        .iter()
        .any(|r| r.top_rule_sp > 0 || r.bottom_rule_sp > 0);
    if has_any_rule || tbl.is_math_align {
        return false;
    }
    let max_cols = tbl
        .rows
        .iter()
        .map(|r| r.cells.iter().map(|c| c.colspan.max(1) as usize).sum::<usize>())
        .max()
        .unwrap_or(0);
    max_cols <= 1
}

#[allow(clippy::too_many_arguments)]
fn emit_paragraph(
    out: &mut String,
    par: &CapturedParagraph,
    arena: &DocumentArena,
    rels: &mut RelRegistry,
    align_override: Option<CellAlign>,
    in_narrow_col: bool,
    cell_font_half_pt: Option<u32>,
    ordered_num_id: Option<u32>,
    in_active_list: bool,
    extra_vmode_footnotes: &[HandleId],
) {
    if par.is_effectively_empty() && par.bookmarks.is_empty() {
        return;
    }

    out.push_str("<w:p>");

    // Center image-only paragraphs automatically
    let is_image_only = !par.inlines.is_empty()
        && par
            .inlines
            .iter()
            .all(|n| matches!(n, InlineNode::Image { .. }));

    // Paragraph properties
    let style_id = match par.role {
        BlockRole::Paragraph => None,
        BlockRole::Title => Some("Title"),
        BlockRole::Author | BlockRole::Date => Some("Author"),
        BlockRole::AbstractTitle => Some("AbstractTitle"),
        BlockRole::AbstractBody => Some("AbstractBody"),
        BlockRole::Heading(1) => Some("Heading1"),
        BlockRole::Heading(2) => Some("Heading2"),
        BlockRole::Heading(3) => Some("Heading3"),
        BlockRole::Heading(_) => Some("Heading4"),
        BlockRole::ListItem { .. } | BlockRole::ListContinuation { .. } => None,
        BlockRole::Caption => Some("Caption"),
        BlockRole::Quote => Some("Quote"),
        BlockRole::CodeBlock => Some("CodeBlock"),
        BlockRole::BibliographyItem => Some("BibliographyItem"),
    };

    let style_default_align = match par.role {
        BlockRole::Title
        | BlockRole::Author
        | BlockRole::Date
        | BlockRole::AbstractTitle => ParAlign::Center,
        BlockRole::Heading(_) | BlockRole::CodeBlock => ParAlign::Left,
        _ => ParAlign::Default,
    };
    let explicit_par_jc = if align_override.is_none()
        && !is_image_only
        && par.align != ParAlign::Default
        && par.align != style_default_align
    {
        match par.align {
            ParAlign::Left => Some("left"),
            ParAlign::Center => Some("center"),
            ParAlign::Right => Some("right"),
            ParAlign::Default => None,
        }
    } else {
        None
    };

    let has_list = matches!(par.role, BlockRole::ListItem { .. })
        || (matches!(par.role, BlockRole::ListContinuation { .. }) && in_active_list);
    if style_id.is_some()
        || has_list
        || align_override.is_some()
        || is_image_only
        || explicit_par_jc.is_some()
    {
        out.push_str("<w:pPr>");
        if let Some(sid) = style_id {
            out.push_str("<w:pStyle w:val=\"");
            out.push_str(sid);
            out.push_str("\"/>");
        }
        match par.role {
            BlockRole::ListItem { ordered, level } => {
                let num_id = if ordered {
                    ordered_num_id.unwrap_or(2)
                } else {
                    1
                };
                let ilvl = level.min(3);
                out.push_str("<w:numPr><w:ilvl w:val=\"");
                out.push_str(&ilvl.to_string());
                out.push_str("\"/><w:numId w:val=\"");
                out.push_str(&num_id.to_string());
                out.push_str("\"/></w:numPr>");
            }
            BlockRole::ListContinuation { level } if in_active_list => {
                let left = 720 * (level.min(3) as u32 + 1);
                out.push_str("<w:ind w:left=\"");
                out.push_str(&left.to_string());
                out.push_str("\"/>");
            }
            _ => {}
        }
        if let Some(al) = align_override {
            let jc = match al {
                CellAlign::Left => "left",
                CellAlign::Center => "center",
                CellAlign::Right => "right",
            };
            out.push_str("<w:jc w:val=\"");
            out.push_str(jc);
            out.push_str("\"/>");
            out.push_str("<w:spacing w:before=\"15\" w:after=\"15\" w:line=\"210\" w:lineRule=\"auto\"/>");
        } else if is_image_only {
            out.push_str("<w:keepNext/><w:jc w:val=\"center\"/><w:spacing w:before=\"60\" w:after=\"40\"/>");
        } else if let Some(jc) = explicit_par_jc {
            out.push_str("<w:jc w:val=\"");
            out.push_str(jc);
            out.push_str("\"/>");
        }
        out.push_str("</w:pPr>");
    }

    // Emit bookmark anchors (for internal cross-references / \label)
    let mut open_bookmarks = Vec::new();
    for bm in &par.bookmarks {
        let bm_id = rels.next_bookmark_id;
        rels.next_bookmark_id += 1;
        out.push_str("<w:bookmarkStart w:id=\"");
        out.push_str(&bm_id.to_string());
        out.push_str("\" w:name=\"");
        push_xml_escaped(out, &sanitize_bookmark_name(bm));
        out.push_str("\"/>");
        open_bookmarks.push(bm_id);
    }

    let inherit_heading_style = matches!(
        par.role,
        BlockRole::Title | BlockRole::Heading(_) | BlockRole::AbstractTitle
    );

    // Strip redundant leading bullet glyph captured from LaTeX `itemize` (either plain
    // text `•` or inline math `$\bullet$`) when Word's `<w:numPr>` bullet is active.
    let mut need_strip_bullet = matches!(par.role, BlockRole::ListItem { ordered: false, .. });

    for inline in &par.inlines {
        if need_strip_bullet {
            match inline {
                InlineNode::Math { math_id, .. } => {
                    if let Some(m) = arena.maths.get(math_id)
                        && m.nodes.len() == 1
                        && let crate::math_noad::MathNode::Symbol { ref text, .. } = m.nodes[0]
                        && matches!(text.as_str(), "•" | "◦" | "▪" | "‣" | "·" | "−" | "–" | "-")
                    {
                        need_strip_bullet = false;
                        continue;
                    }
                    need_strip_bullet = false;
                }
                InlineNode::Text { text, style } => {
                    let trimmed = text.trim_start();
                    if let Some(rest) = trimmed
                        .strip_prefix('•')
                        .or_else(|| trimmed.strip_prefix('◦'))
                        .or_else(|| trimmed.strip_prefix('▪'))
                        .or_else(|| trimmed.strip_prefix('‣'))
                        .or_else(|| trimmed.strip_prefix('–'))
                        .or_else(|| trimmed.strip_prefix('-'))
                    {
                        need_strip_bullet = false;
                        let cleaned = rest.trim_start();
                        if !cleaned.is_empty() {
                            emit_text_run(
                                out,
                                cleaned,
                                style,
                                inherit_heading_style,
                                false,
                                cell_font_half_pt,
                            );
                        }
                        continue;
                    }
                    if !trimmed.is_empty() {
                        need_strip_bullet = false;
                    }
                }
                _ => {
                    need_strip_bullet = false;
                }
            }
        }
        emit_inline(
            out,
            inline,
            arena,
            rels,
            inherit_heading_style,
            in_narrow_col,
            cell_font_half_pt,
        );
    }

    for &fn_handle in extra_vmode_footnotes {
        let docx_fn_id = rels.register_footnote(fn_handle);
        // ECMA-376 §17.11.14: `w:customMarkFollows="1"` MUST be followed by a `<w:t>`
        // inside the same run; a zero-width space satisfies Word's parser for back-to-back
        // custom footnotes (`\thanks`, `\footnotetext`) without drawing a visible marker.
        out.push_str("<w:r><w:footnoteReference w:customMarkFollows=\"1\" w:id=\"");
        out.push_str(&docx_fn_id.to_string());
        out.push_str("\"/><w:t>&#x200B;</w:t></w:r>");
    }

    for bm_id in open_bookmarks {
        out.push_str("<w:bookmarkEnd w:id=\"");
        out.push_str(&bm_id.to_string());
        out.push_str("\"/>");
    }

    out.push_str("</w:p>");
}

fn emit_inline(
    out: &mut String,
    inline: &InlineNode,
    arena: &DocumentArena,
    rels: &mut RelRegistry,
    suppress_explicit_bold_size: bool,
    in_narrow_col: bool,
    size_override: Option<u32>,
) {
    match inline {
        InlineNode::Text { text, style } => {
            emit_text_run(out, text, style, suppress_explicit_bold_size, false, size_override);
        }
        InlineNode::Math {
            math_id, vshift_sp, ..
        } => {
            if let Some(math) = arena.maths.get(math_id) {
                if let Some(url_text) = try_extract_url_math_text(math, false) {
                    let style = RunStyle {
                        monospace: true,
                        ..Default::default()
                    };
                    emit_text_run(out, &url_text, &style, false, false, size_override);
                } else if let Some(ul_text) = try_extract_plain_underline_text(math) {
                    emit_underlined_text_run(out, &ul_text, size_override);
                } else if let Some(script) = try_extract_plain_empty_base_script(math, arena)
                    .or_else(|| {
                        if *vshift_sp != 0 {
                            try_extract_plain_boxed_script(math, arena, *vshift_sp < 0)
                        } else {
                            None
                        }
                    })
                {
                    emit_plain_script_run(
                        out,
                        &script,
                        suppress_explicit_bold_size,
                        false,
                        size_override,
                    );
                } else {
                    emit_inline_omml(out, math, Some(arena));
                }
            }
        }
        InlineNode::Image { image_id } => {
            if let Some(img) = arena.images.get(image_id) {
                emit_image_run(out, img, arena.enable_pdf_raster, in_narrow_col, rels);
            }
        }
        InlineNode::FootnoteRef { footnote_id } => {
            let docx_fn_id = rels.register_footnote(*footnote_id);
            if footnote_uses_custom_mark(*footnote_id, arena) {
                out.push_str("<w:r><w:rPr><w:rStyle w:val=\"FootnoteReference\"/></w:rPr><w:footnoteReference w:customMarkFollows=\"1\" w:id=\"");
                out.push_str(&docx_fn_id.to_string());
                out.push_str("\"/><w:t>&#x200B;</w:t></w:r>");
            } else {
                out.push_str("<w:r><w:rPr><w:rStyle w:val=\"FootnoteReference\"/></w:rPr><w:footnoteReference w:id=\"");
                out.push_str(&docx_fn_id.to_string());
                out.push_str("\"/></w:r>");
            }
        }
        InlineNode::Hyperlink { target, children } => {
            let is_external = matches!(target, LinkTarget::External(_));
            match target {
                LinkTarget::External(uri) => {
                    let rid = rels.add_hyperlink(uri);
                    out.push_str("<w:hyperlink r:id=\"");
                    out.push_str(&rid);
                    out.push_str("\">");
                }
                LinkTarget::Internal(anchor) => {
                    out.push_str("<w:hyperlink w:anchor=\"");
                    push_xml_escaped(out, &sanitize_bookmark_name(anchor));
                    out.push_str("\">");
                }
            }
            for child in children {
                match child {
                    InlineNode::Text { text, style } => {
                        emit_text_run(
                            out,
                            text,
                            style,
                            suppress_explicit_bold_size,
                            true,
                            size_override,
                        );
                    }
                    InlineNode::Math {
                        math_id, vshift_sp, ..
                    } if is_external => {
                        if let Some(math) = arena.maths.get(math_id) {
                            if let Some(url_text) = try_extract_url_math_text(math, true) {
                                let style = RunStyle {
                                    monospace: true,
                                    ..Default::default()
                                };
                                emit_text_run(out, &url_text, &style, false, true, size_override);
                            } else if let Some(script) =
                                try_extract_plain_empty_base_script(math, arena).or_else(|| {
                                    if *vshift_sp != 0 {
                                        try_extract_plain_boxed_script(math, arena, *vshift_sp < 0)
                                    } else {
                                        None
                                    }
                                })
                            {
                                emit_plain_script_run(
                                    out,
                                    &script,
                                    suppress_explicit_bold_size,
                                    true,
                                    size_override,
                                );
                            } else {
                                emit_inline_omml(out, math, Some(arena));
                            }
                        }
                    }
                    other => emit_inline(
                        out,
                        other,
                        arena,
                        rels,
                        suppress_explicit_bold_size,
                        in_narrow_col,
                        size_override,
                    ),
                }
            }
            out.push_str("</w:hyperlink>");
        }
        InlineNode::LineBreak => {
            out.push_str("<w:r><w:br/></w:r>");
        }
    }
}

fn emit_text_run(
    out: &mut String,
    text: &str,
    style: &RunStyle,
    suppress_explicit_bold_size: bool,
    is_hyperlink: bool,
    size_override: Option<u32>,
) {
    if text.is_empty() {
        return;
    }
    out.push_str("<w:r>");
    let emit_bold = style.bold && !suppress_explicit_bold_size;
    let emit_sz = if let Some(ov) = size_override {
        Some(ov)
    } else if suppress_explicit_bold_size {
        None
    } else {
        // Only emit explicit run font size when noticeably different from 9-11pt default
        style
            .font_size_half_pt
            .filter(|&hp| !(18..=22).contains(&hp))
    };
    let has_rpr = is_hyperlink
        || emit_bold
        || style.italic
        || style.monospace
        || style.small_caps
        || emit_sz.is_some()
        || style.color_hex.is_some()
        || style.superscript
        || style.subscript;

    if has_rpr {
        out.push_str("<w:rPr>");
        if is_hyperlink {
            out.push_str("<w:rStyle w:val=\"Hyperlink\"/>");
        }
        if style.monospace {
            out.push_str(
                "<w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\" w:eastAsia=\"SimSun\" w:cs=\"Consolas\"/>",
            );
        }
        if emit_bold {
            out.push_str("<w:b/><w:bCs/>");
        }
        if style.italic {
            out.push_str("<w:i/><w:iCs/>");
        }
        if style.small_caps {
            out.push_str("<w:smallCaps/>");
        }
        if let Some(ref hex) = style.color_hex {
            out.push_str("<w:color w:val=\"");
            push_xml_escaped(out, hex);
            out.push_str("\"/>");
        }
        if let Some(hp) = emit_sz {
            out.push_str("<w:sz w:val=\"");
            out.push_str(&hp.to_string());
            out.push_str("\"/><w:szCs w:val=\"");
            out.push_str(&hp.to_string());
            out.push_str("\"/>");
        }
        if style.superscript {
            out.push_str("<w:vertAlign w:val=\"superscript\"/>");
        } else if style.subscript {
            out.push_str("<w:vertAlign w:val=\"subscript\"/>");
        }
        out.push_str("</w:rPr>");
    }

    out.push_str("<w:t xml:space=\"preserve\">");
    push_xml_escaped(out, text);
    out.push_str("</w:t></w:r>");
}

fn emit_underlined_text_run(out: &mut String, text: &str, size_override: Option<u32>) {
    if text.is_empty() {
        return;
    }
    out.push_str("<w:r><w:rPr><w:u w:val=\"single\"/>");
    if let Some(hp) = size_override {
        out.push_str("<w:sz w:val=\"");
        out.push_str(&hp.to_string());
        out.push_str("\"/><w:szCs w:val=\"");
        out.push_str(&hp.to_string());
        out.push_str("\"/>");
    }
    out.push_str("</w:rPr><w:t xml:space=\"preserve\">");
    push_xml_escaped(out, text);
    out.push_str("</w:t></w:r>");
}

/// Detects LaTeX text-mode `\underline{...}` (which TeX expands to `$\underline{\hbox{...}}$`,
/// producing a single `MathNode::Bar { is_over: false, base }` of pure `MathNode::Text` runs).
/// Emitting as a native Word underlined run lets it inherit table cell font sizes and title styles.
fn try_extract_plain_underline_text(math: &crate::math_noad::CapturedMath) -> Option<String> {
    if math.nodes.len() != 1 {
        return None;
    }
    let crate::math_noad::MathNode::Bar {
        base,
        is_over: false,
    } = &math.nodes[0]
    else {
        return None;
    };
    if base.is_empty() {
        return None;
    }
    let mut buf = String::new();
    for node in base {
        match node {
            crate::math_noad::MathNode::Text(t) => buf.push_str(t),
            _ => return None,
        }
    }
    if buf.is_empty() { None } else { Some(buf) }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PlainEmptyBaseScript {
    text: String,
    is_sup: bool,
    bold: bool,
    italic: bool,
}

fn emit_plain_script_run(
    out: &mut String,
    script: &PlainEmptyBaseScript,
    suppress_explicit_bold_size: bool,
    is_hyperlink: bool,
    size_override: Option<u32>,
) {
    let style = RunStyle {
        bold: script.bold,
        italic: script.italic,
        superscript: script.is_sup,
        subscript: !script.is_sup,
        ..Default::default()
    };
    emit_text_run(
        out,
        &script.text,
        &style,
        suppress_explicit_bold_size,
        is_hyperlink,
        size_override,
    );
}

/// Detects standalone inline empty-base superscript/subscript math such as author affiliation
/// markers (`$^{1,*}$`, `$^1$`, `$^{\dagger}$`, `\textsuperscript{1,*}`) or chemical/text
/// subscripts (`H$_2$O`, `\textsubscript{max}`) whose script consists purely of plain text,
/// digits, punctuation, or footnote/author symbols. Degrading these to native Word
/// `<w:vertAlign w:val="superscript|subscript"/>` runs prevents Word/WPS from showing a
/// dotted `<m:e/>` placeholder box (`⬚`) and eliminates extra spacing gaps.
fn try_extract_plain_empty_base_script(
    math: &crate::math_noad::CapturedMath,
    arena: &DocumentArena,
) -> Option<PlainEmptyBaseScript> {
    if math.is_display {
        return None;
    }
    let single = extract_single_non_empty_math_node(&math.nodes, arena, 0)?;
    let crate::math_noad::MathNode::Scripts {
        base,
        sub,
        sup,
        limits_mode,
    } = single
    else {
        return None;
    };
    if *limits_mode == 0x81 || !is_math_node_empty(base, arena, 0) {
        return None;
    }
    let (script_nodes, is_sup) = match (sub.as_deref(), sup.as_deref()) {
        (None, Some(sp)) => (sp, true),
        (Some(sb), None) => (sb, false),
        _ => return None,
    };

    let mut state = PlainScriptCollectState::default();
    if !collect_plain_script_text(script_nodes, arena, &mut state, 0) {
        return None;
    }
    if state.text.trim().is_empty() {
        return None;
    }
    Some(PlainEmptyBaseScript {
        text: state.text,
        is_sup,
        bold: state.saw_bold && !state.saw_non_bold,
        italic: state.saw_explicit_italic && !state.saw_non_italic,
    })
}

/// Detects plain symbol inline math nested inside a raised/lowered TeX hbox
/// (e.g. LaTeX2e 2026+ `\textsuperscript{2,$\dagger$}` where `$\dagger$` sits directly
/// inside `\raise...\hbox{...}` instead of a math `Scripts` noad).
fn try_extract_plain_boxed_script(
    math: &crate::math_noad::CapturedMath,
    arena: &DocumentArena,
    is_sup: bool,
) -> Option<PlainEmptyBaseScript> {
    if math.is_display || math.nodes.is_empty() {
        return None;
    }
    let mut state = PlainScriptCollectState::default();
    if !collect_plain_script_text(&math.nodes, arena, &mut state, 0) {
        return None;
    }
    if state.text.trim().is_empty() {
        return None;
    }
    Some(PlainEmptyBaseScript {
        text: state.text,
        is_sup,
        bold: state.saw_bold && !state.saw_non_bold,
        italic: state.saw_explicit_italic && !state.saw_non_italic,
    })
}

fn extract_single_non_empty_math_node<'a>(
    nodes: &'a [crate::math_noad::MathNode],
    arena: &'a DocumentArena,
    depth: u8,
) -> Option<&'a crate::math_noad::MathNode> {
    if depth > 4 {
        return None;
    }
    let mut found: Option<&crate::math_noad::MathNode> = None;
    for node in nodes {
        if is_math_node_empty(node, arena, depth) {
            continue;
        }
        if found.is_some() {
            return None;
        }
        found = Some(node);
    }
    match found? {
        crate::math_noad::MathNode::Group(children) => {
            extract_single_non_empty_math_node(children, arena, depth + 1)
        }
        crate::math_noad::MathNode::MathRef(mid) => {
            let nested = arena.maths.get(mid)?;
            extract_single_non_empty_math_node(&nested.nodes, arena, depth + 1)
        }
        other => Some(other),
    }
}

fn is_math_node_empty(
    node: &crate::math_noad::MathNode,
    arena: &DocumentArena,
    depth: u8,
) -> bool {
    if depth > 4 {
        return false;
    }
    match node {
        crate::math_noad::MathNode::Text(s) => s.trim().is_empty(),
        crate::math_noad::MathNode::Symbol { text, .. } => text.is_empty(),
        crate::math_noad::MathNode::Group(children) => {
            children.iter().all(|c| is_math_node_empty(c, arena, depth + 1))
        }
        crate::math_noad::MathNode::MathRef(mid) => arena
            .maths
            .get(mid)
            .is_none_or(|m| m.nodes.iter().all(|c| is_math_node_empty(c, arena, depth + 1))),
        _ => false,
    }
}

#[derive(Default)]
struct PlainScriptCollectState {
    text: String,
    saw_bold: bool,
    saw_non_bold: bool,
    saw_explicit_italic: bool,
    saw_non_italic: bool,
}

fn collect_plain_script_text(
    nodes: &[crate::math_noad::MathNode],
    arena: &DocumentArena,
    state: &mut PlainScriptCollectState,
    depth: u8,
) -> bool {
    use crate::math_font_map::MathVariant;
    use crate::math_noad::MathNode;

    if depth > 4 {
        return false;
    }
    for node in nodes {
        match node {
            MathNode::Text(t) => {
                for ch in t.chars() {
                    if !is_plain_script_char(ch) {
                        return false;
                    }
                    state.text.push(normalize_plain_script_char(ch));
                }
                if !t.trim().is_empty() {
                    state.saw_non_bold = true;
                    state.saw_non_italic = true;
                }
            }
            MathNode::Symbol {
                text,
                variant,
                is_large_op,
                ..
            } => {
                if *is_large_op
                    || matches!(
                        variant,
                        MathVariant::DoubleStruck | MathVariant::Script | MathVariant::Fraktur
                    )
                {
                    return false;
                }
                for ch in text.chars() {
                    if !is_plain_script_char(ch) {
                        return false;
                    }
                    state.text.push(normalize_plain_script_char(ch));
                }
                if !text.trim().is_empty() {
                    match variant {
                        MathVariant::Bold => {
                            state.saw_bold = true;
                            state.saw_non_italic = true;
                        }
                        MathVariant::Italic => {
                            state.saw_explicit_italic = true;
                            state.saw_non_bold = true;
                        }
                        MathVariant::BoldItalic => {
                            state.saw_bold = true;
                            state.saw_explicit_italic = true;
                        }
                        _ => {
                            state.saw_non_bold = true;
                            state.saw_non_italic = true;
                        }
                    }
                }
            }
            MathNode::Group(children) => {
                if !collect_plain_script_text(children, arena, state, depth + 1) {
                    return false;
                }
            }
            MathNode::MathRef(mid) => {
                let Some(nested) = arena.maths.get(mid) else {
                    return false;
                };
                if !collect_plain_script_text(&nested.nodes, arena, state, depth + 1) {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}

fn normalize_plain_script_char(ch: char) -> char {
    match ch {
        // TeX math-mode `*` decodes from `cmsy` 0x03 to U+2217 (`∗`), which Times New Roman
        // lacks; map back to standard ASCII `*` for clean native Word text rendering.
        '∗' => '*',
        other => other,
    }
}

fn is_plain_script_char(ch: char) -> bool {
    let cp = ch as u32;
    if (0x1D400..=0x1D7FF).contains(&cp) {
        // Mathematical Alphanumeric Symbols (e.g. blackboard-bold digits `𝟙`) should remain in OMML.
        return false;
    }
    ch.is_alphanumeric()
        || matches!(
            ch,
            ' ' | '\u{00A0}'
                | '\u{2009}'
                | ','
                | '.'
                | ';'
                | ':'
                | '-'
                | '–'
                | '—'
                | '−'
                | '+'
                | '/'
                | '('
                | ')'
                | '['
                | ']'
                | '*'
                | '∗'
                | '⋆'
                | '†'
                | '‡'
                | '§'
                | '¶'
                | '✉'
                | '★'
                | '☆'
                | '✦'
                | '✧'
                | '✱'
                | '✽'
                | '♠'
                | '♡'
                | '♢'
                | '♣'
                | '♤'
                | '♥'
                | '♦'
                | '♧'
                | '⋄'
                | '◊'
                | '◇'
                | '◆'
                | '△'
                | '▲'
                | '▽'
                | '▼'
                | '○'
                | '●'
                | '□'
                | '■'
                | '•'
                | '°'
                | '∘'
                | '♯'
                | '♭'
                | '♮'
                | '#'
                | '@'
                | '&'
                | '%'
                | '!'
                | '?'
                | '~'
                | '|'
                | '‖'
                | '✓'
                | '✗'
                | '⊤'
                | '⊥'
                | '′'
                | '″'
                | '™'
                | '®'
                | '©'
        )
}

fn emit_author_layout_table_contents(
    out: &mut String,
    tbl: &CapturedTable,
    arena: &DocumentArena,
    rels: &mut RelRegistry,
    in_narrow_col: bool,
    depth: u8,
) {
    if depth > 6 {
        return;
    }
    for row in &tbl.rows {
        for cell in &row.cells {
            for &(kind, hid) in &cell.block_handles {
                match kind {
                    ANCHOR_PAR => {
                        if let Some(par) = arena.paragraphs.get(&hid)
                            && !par.is_effectively_empty()
                        {
                            let mut author_par = par.clone();
                            author_par.role = BlockRole::Author;
                            emit_paragraph(
                                out,
                                &author_par,
                                arena,
                                rels,
                                None,
                                in_narrow_col,
                                None,
                                None,
                                false,
                                &[],
                            );
                        }
                    }
                    ANCHOR_TABLE_START => {
                        if let Some(nested) = arena.tables.get(&hid) {
                            let nested_has_rule = nested
                                .rows
                                .iter()
                                .any(|r| r.top_rule_sp > 0 || r.bottom_rule_sp > 0);
                            let nested_max_cols = nested
                                .rows
                                .iter()
                                .map(|r| {
                                    r.cells
                                        .iter()
                                        .map(|c| c.colspan.max(1) as usize)
                                        .sum::<usize>()
                                })
                                .max()
                                .unwrap_or(0);
                            if !nested_has_rule && nested_max_cols <= 1 {
                                emit_author_layout_table_contents(
                                    out,
                                    nested,
                                    arena,
                                    rels,
                                    in_narrow_col,
                                    depth + 1,
                                );
                            } else {
                                // Multi-column author grid (e.g. 2-col author tabular inside \author)
                                emit_table_or_math_align(
                                    out,
                                    nested,
                                    arena,
                                    rels,
                                    in_narrow_col,
                                    false,
                                );
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_flattened_cell_stack(
    out: &mut String,
    tbl: &CapturedTable,
    arena: &DocumentArena,
    rels: &mut RelRegistry,
    align: CellAlign,
    in_narrow_col: bool,
    cell_font_half_pt: Option<u32>,
    depth: u8,
) -> bool {
    if depth > 6 {
        return false;
    }
    let mut emitted_any = false;
    for row in &tbl.rows {
        for cell in &row.cells {
            for &(kind, hid) in &cell.block_handles {
                match kind {
                    ANCHOR_PAR => {
                        if let Some(par) = arena.paragraphs.get(&hid)
                            && !par.is_effectively_empty()
                        {
                            emit_paragraph(
                                out,
                                par,
                                arena,
                                rels,
                                Some(align),
                                in_narrow_col,
                                cell_font_half_pt,
                                None,
                                false,
                                &[],
                            );
                            emitted_any = true;
                        }
                    }
                    ANCHOR_MATH => {
                        if let Some(math) = arena.maths.get(&hid) {
                            out.push_str("<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr>");
                            emit_inline_omml(out, math, Some(arena));
                            out.push_str("</w:p>");
                            emitted_any = true;
                        }
                    }
                    ANCHOR_TABLE_START => {
                        if let Some(nested) = arena.tables.get(&hid) {
                            if is_inline_cell_stack_table(nested) {
                                emitted_any |= emit_flattened_cell_stack(
                                    out,
                                    nested,
                                    arena,
                                    rels,
                                    align,
                                    in_narrow_col,
                                    cell_font_half_pt,
                                    depth + 1,
                                );
                            } else {
                                emit_table_or_math_align(
                                    out,
                                    nested,
                                    arena,
                                    rels,
                                    in_narrow_col,
                                    false,
                                );
                                emitted_any = true;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    emitted_any
}

fn nested_table_max_line_chars(tbl: &CapturedTable, arena: &DocumentArena, depth: u8) -> usize {
    if depth > 4 {
        return 0;
    }
    let mut max_len = 0usize;
    for row in &tbl.rows {
        for cell in &row.cells {
            for &(kind, hid) in &cell.block_handles {
                if kind == ANCHOR_PAR
                    && let Some(p) = arena.paragraphs.get(&hid)
                {
                    max_len = max_len.max(p.plain_text().trim().chars().count());
                } else if kind == ANCHOR_TABLE_START
                    && let Some(nested) = arena.tables.get(&hid)
                {
                    max_len = max_len.max(nested_table_max_line_chars(nested, arena, depth + 1));
                }
            }
        }
    }
    max_len
}

fn emit_table_or_math_align(
    out: &mut String,
    tbl: &CapturedTable,
    arena: &DocumentArena,
    rels: &mut RelRegistry,
    in_narrow_col: bool,
    in_front_matter: bool,
) {
    if tbl.rows.is_empty() {
        return;
    }

    // If this `\halign` came from a display math alignment (`align`, `gather`, `eqnarray`),
    // collect math cells and any per-row equation number tag (`(2.1)`, `(19)`) from `\place@tag`.
    if tbl.is_math_align {
        let mut numbered_rows: Vec<(Vec<&CapturedMath>, Option<String>)> = Vec::new();
        let mut any_eqno = false;
        for row in &tbl.rows {
            let mut row_maths = Vec::new();
            let mut row_eqno: Option<String> = None;
            for cell in &row.cells {
                for &(kind, hid) in &cell.block_handles {
                    if kind == ANCHOR_MATH
                        && let Some(m) = arena.maths.get(&hid)
                        && !m.nodes.is_empty()
                    {
                        row_maths.push(m);
                    } else if kind == ANCHOR_PAR
                        && let Some(par) = arena.paragraphs.get(&hid)
                    {
                        let mut cell_had_math = false;
                        for inl in &par.inlines {
                            if let InlineNode::Math { math_id, .. } = inl
                                && let Some(m) = arena.maths.get(math_id)
                                && !m.nodes.is_empty()
                            {
                                row_maths.push(m);
                                cell_had_math = true;
                            }
                        }
                        if !cell_had_math {
                            let pt = par.plain_text();
                            let trimmed = pt.trim();
                            if crate::omml::looks_like_eqno_tag(trimmed) {
                                row_eqno = Some(trimmed.to_owned());
                                any_eqno = true;
                            }
                        }
                    }
                }
            }
            if !row_maths.is_empty() {
                numbered_rows.push((row_maths, row_eqno));
            }
        }
        if !numbered_rows.is_empty() {
            if any_eqno {
                let refs: Vec<(Vec<&CapturedMath>, Option<&str>)> = numbered_rows
                    .iter()
                    .map(|(ms, eq)| (ms.clone(), eq.as_deref()))
                    .collect();
                crate::omml::emit_numbered_eqarr_table(out, &refs, in_narrow_col, Some(arena));
            } else {
                let math_rows: Vec<Vec<&CapturedMath>> =
                    numbered_rows.into_iter().map(|(ms, _)| ms).collect();
                emit_eqarr_paragraph(out, &math_rows, Some(arena));
            }
            return;
        }
    }

    // Unwrap borderless 1-column author/layout tabular blocks (e.g. ieeeconf/iccv/neurips `\author`)
    // directly into centered Author paragraphs (or nested multi-col author grids) instead of a boxed table.
    if is_author_layout_table(tbl, in_front_matter) {
        emit_author_layout_table_contents(out, tbl, arena, rels, in_narrow_col, 0);
        return;
    }

    // Drop completely empty layout tables (e.g. invisible spacing alignments)
    let has_visible_content = tbl.rows.iter().any(|r| {
        r.cells.iter().any(|c| {
            c.block_handles.iter().any(|&(kind, hid)| match kind {
                ANCHOR_PAR => arena
                    .paragraphs
                    .get(&hid)
                    .is_some_and(|p| !p.is_effectively_empty()),
                ANCHOR_MATH => arena.maths.get(&hid).is_some_and(|m| !m.nodes.is_empty()),
                ANCHOR_IMAGE | ANCHOR_TABLE_START => true,
                _ => false,
            })
        })
    });
    if !has_visible_content {
        return;
    }

    // Compute total grid columns and content-proportional column widths
    let max_cols = tbl
        .rows
        .iter()
        .map(|r| {
            r.cells
                .iter()
                .map(|c| c.colspan.max(1) as usize)
                .sum::<usize>()
        })
        .max()
        .unwrap_or(1)
        .max(1);

    let mut col_weights = vec![3usize; max_cols];
    for row in &tbl.rows {
        let mut c_idx = 0usize;
        for cell in &row.cells {
            let span = cell.colspan.max(1) as usize;
            if span == 1 && c_idx < max_cols {
                let mut len = 0usize;
                for &(kind, hid) in &cell.block_handles {
                    if kind == ANCHOR_PAR
                        && let Some(p) = arena.paragraphs.get(&hid)
                    {
                        len = len.max(p.plain_text().trim().chars().count());
                    } else if kind == ANCHOR_TABLE_START
                        && let Some(nested) = arena.tables.get(&hid)
                    {
                        len = len.max(nested_table_max_line_chars(nested, arena, 0));
                    }
                }
                col_weights[c_idx] = col_weights[c_idx].max(len.clamp(3, 28));
            }
            c_idx += span;
        }
    }

    let total_width_dxa: usize = if in_narrow_col { 4680 } else { 9360 };
    let min_col_dxa: usize = if max_cols >= 11 { 260 } else { 360 };
    let weight_sum: usize = col_weights.iter().sum::<usize>().max(1);
    let col_widths: Vec<usize> = col_weights
        .iter()
        .map(|&w| ((total_width_dxa * w) / weight_sum).max(min_col_dxa))
        .collect();

    // Compact table font size so wide benchmark tables fit cleanly without mid-word breaks
    let cell_font_half_pt = if max_cols >= 12 {
        Some(13) // 6.5pt for ultra-wide 12+ col benchmark tables
    } else if (in_narrow_col && max_cols >= 6) || max_cols >= 9 {
        Some(15) // 7.5pt
    } else if in_narrow_col || max_cols >= 5 {
        Some(17) // 8.5pt
    } else {
        Some(18) // 9pt
    };

    // Only paint top/bottom rules if the LaTeX table actually had horizontal rules
    // (\hline / \toprule / \midrule / \bottomrule). Borderless layout alignments stay clean.
    let has_any_rule = tbl
        .rows
        .iter()
        .any(|r| r.top_rule_sp > 0 || r.bottom_rule_sp > 0);
    let top_rule = tbl.rows.first().map(|r| r.top_rule_sp).unwrap_or(0);
    let bot_rule = tbl.rows.last().map(|r| r.bottom_rule_sp).unwrap_or(0);

    out.push_str("<w:tbl>");
    out.push_str("<w:tblPr>");
    out.push_str("<w:tblStyle w:val=\"AcademicTable\"/>");
    out.push_str("<w:tblW w:w=\"5000\" w:type=\"pct\"/>");
    out.push_str("<w:tblLayout w:type=\"autofit\"/>");
    out.push_str("<w:jc w:val=\"center\"/>");
    if in_narrow_col && max_cols >= 5 {
        out.push_str("<w:tblCellMar><w:top w:w=\"24\" w:type=\"dxa\"/><w:left w:w=\"28\" w:type=\"dxa\"/><w:bottom w:w=\"24\" w:type=\"dxa\"/><w:right w:w=\"28\" w:type=\"dxa\"/></w:tblCellMar>");
    }
    out.push_str("<w:tblBorders>");
    if top_rule > 0 || has_any_rule {
        let sz = if top_rule > 0 {
            rule_sp_to_eighth_pt(top_rule)
        } else {
            10
        };
        out.push_str("<w:top w:val=\"single\" w:sz=\"");
        out.push_str(&sz.to_string());
        out.push_str("\" w:space=\"0\" w:color=\"000000\"/>");
    } else {
        out.push_str("<w:top w:val=\"none\"/>");
    }
    if bot_rule > 0 || has_any_rule {
        let sz = if bot_rule > 0 {
            rule_sp_to_eighth_pt(bot_rule)
        } else {
            10
        };
        out.push_str("<w:bottom w:val=\"single\" w:sz=\"");
        out.push_str(&sz.to_string());
        out.push_str("\" w:space=\"0\" w:color=\"000000\"/>");
    } else {
        out.push_str("<w:bottom w:val=\"none\"/>");
    }
    out.push_str("<w:left w:val=\"none\"/><w:right w:val=\"none\"/>");
    out.push_str("<w:insideH w:val=\"none\"/><w:insideV w:val=\"none\"/>");
    out.push_str("</w:tblBorders>");
    out.push_str("</w:tblPr>");

    out.push_str("<w:tblGrid>");
    for &col_w in &col_widths {
        out.push_str("<w:gridCol w:w=\"");
        out.push_str(&col_w.to_string());
        out.push_str("\"/>");
    }
    out.push_str("</w:tblGrid>");

    // Filter out empty dummy alignment rows produced by `\cmidrule` / `\cline` while
    // promoting their horizontal rule divider onto the adjacent visible row's border.
    // Never fabricate a fake rule for empty spacing rows inside borderless layout tables.
    let mut visible_rows: Vec<(&crate::ir::CapturedTableRow, i32, i32)> =
        Vec::with_capacity(tbl.rows.len());
    let mut pending_top_rule: i32 = 0;
    for row in &tbl.rows {
        let row_has_content = row.cells.iter().any(|c| {
            c.block_handles.iter().any(|&(kind, hid)| match kind {
                ANCHOR_PAR => arena
                    .paragraphs
                    .get(&hid)
                    .is_some_and(|p| !p.is_effectively_empty()),
                ANCHOR_MATH => arena.maths.get(&hid).is_some_and(|m| !m.nodes.is_empty()),
                ANCHOR_IMAGE | ANCHOR_TABLE_START => true,
                _ => false,
            })
        });
        if row_has_content {
            visible_rows.push((
                row,
                row.top_rule_sp.max(pending_top_rule),
                row.bottom_rule_sp,
            ));
            pending_top_rule = 0;
        } else if has_any_rule {
            let rule_sp = row.top_rule_sp.max(row.bottom_rule_sp).max(26214);
            if let Some(last) = visible_rows.last_mut() {
                last.2 = last.2.max(rule_sp);
            } else {
                pending_top_rule = pending_top_rule.max(rule_sp);
            }
        }
    }

    let row_count = visible_rows.len();
    // Mark multi-row booktabs headers (all rows up to the first `\midrule` within rows 0..3)
    // with `<w:tblHeader/>` so split tables repeat their complete column header block.
    // Never set `<w:tblHeader/>` on borderless layout tables (e.g. multi-col author blocks).
    let header_rows = if !has_any_rule || row_count <= 1 {
        0usize
    } else {
        let mut h_end = 1usize;
        for idx in 0..row_count.min(3) {
            let (_, _, bot_r) = visible_rows[idx];
            let next_top = visible_rows.get(idx + 1).map(|x| x.1).unwrap_or(0);
            let row_has_span = visible_rows[idx].0.cells.iter().any(|c| c.colspan > 1);
            if idx + 1 < row_count && (bot_r > 0 || next_top > 0) {
                h_end = idx + 1;
                // If this row was a grouped `\multicolumn` banner (followed by `\cmidrule`),
                // keep extending to include the sub-header row right beneath it!
                if row_has_span && idx + 2 < row_count {
                    continue;
                }
                break;
            }
            if row_has_span && idx + 2 < row_count {
                h_end = idx + 2;
            }
        }
        h_end.min(row_count.saturating_sub(1)).min(3)
    };

    for (r_idx, &(row, eff_top_rule, eff_bot_rule)) in visible_rows.iter().enumerate() {
        out.push_str("<w:tr>");
        if r_idx < header_rows {
            out.push_str("<w:trPr><w:tblHeader/></w:trPr>");
        }
        let mut emitted_cols = 0usize;
        for cell in &row.cells {
            let span = cell.colspan.max(1) as usize;
            emitted_cols += span;
            out.push_str("<w:tc><w:tcPr>");
            if span > 1 {
                out.push_str("<w:gridSpan w:val=\"");
                out.push_str(&span.to_string());
                out.push_str("\"/>");
            }
            let has_top = eff_top_rule > 0 && r_idx > 0;
            let has_bot = eff_bot_rule > 0 && r_idx + 1 < row_count;
            if has_top || has_bot {
                out.push_str("<w:tcBorders>");
                if has_top {
                    let sz = rule_sp_to_eighth_pt(eff_top_rule);
                    out.push_str("<w:top w:val=\"single\" w:sz=\"");
                    out.push_str(&sz.to_string());
                    out.push_str("\" w:space=\"0\" w:color=\"000000\"/>");
                }
                if has_bot {
                    let sz = rule_sp_to_eighth_pt(eff_bot_rule);
                    out.push_str("<w:bottom w:val=\"single\" w:sz=\"");
                    out.push_str(&sz.to_string());
                    out.push_str("\" w:space=\"0\" w:color=\"000000\"/>");
                }
                out.push_str("</w:tcBorders>");
            }
            out.push_str("<w:vAlign w:val=\"center\"/>");
            out.push_str("</w:tcPr>");

            let mut emitted_any = false;
            for &(kind, hid) in &cell.block_handles {
                match kind {
                    ANCHOR_PAR => {
                        if let Some(par) = arena.paragraphs.get(&hid)
                            && !par.is_effectively_empty()
                        {
                            emit_paragraph(
                                out,
                                par,
                                arena,
                                rels,
                                Some(cell.align),
                                in_narrow_col,
                                cell_font_half_pt,
                                None,
                                false,
                                &[],
                            );
                            emitted_any = true;
                        }
                    }
                    ANCHOR_MATH => {
                        if let Some(math) = arena.maths.get(&hid) {
                            out.push_str("<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr>");
                            emit_inline_omml(out, math, Some(arena));
                            out.push_str("</w:p>");
                            emitted_any = true;
                        }
                    }
                    ANCHOR_TABLE_START => {
                        if let Some(nested) = arena.tables.get(&hid) {
                            if is_inline_cell_stack_table(nested) {
                                emitted_any |= emit_flattened_cell_stack(
                                    out,
                                    nested,
                                    arena,
                                    rels,
                                    cell.align,
                                    in_narrow_col,
                                    cell_font_half_pt,
                                    0,
                                );
                            } else {
                                emit_table_or_math_align(
                                    out,
                                    nested,
                                    arena,
                                    rels,
                                    in_narrow_col,
                                    false,
                                );
                                emitted_any = true;
                            }
                        }
                    }
                    ANCHOR_IMAGE => {
                        if let Some(img) = arena.images.get(&hid) {
                            emit_standalone_image_paragraph(
                                out,
                                img,
                                arena.enable_pdf_raster,
                                in_narrow_col,
                                rels,
                            );
                            emitted_any = true;
                        }
                    }
                    _ => {}
                }
            }
            if !emitted_any {
                out.push_str("<w:p/>");
            }
            out.push_str("</w:tc>");
        }
        while emitted_cols < max_cols {
            out.push_str("<w:tc><w:p/></w:tc>");
            emitted_cols += 1;
        }
        out.push_str("</w:tr>");
    }

    out.push_str("</w:tbl>");
    out.push_str("<w:p><w:pPr><w:spacing w:before=\"0\" w:after=\"40\"/></w:pPr></w:p>");
}

fn rule_sp_to_eighth_pt(sp: i32) -> u32 {
    // 1 pt = 65536 sp; Word border sz is in 1/8 pt (0.5pt = 4, 1pt = 8, 1.5pt = 12).
    let eighth = ((sp as i64) * 8 + 32768) / 65536;
    eighth.clamp(4, 16) as u32
}

fn emit_standalone_image_paragraph(
    out: &mut String,
    img: &CapturedImage,
    enable_pdf_raster: bool,
    two_column: bool,
    rels: &mut RelRegistry,
) {
    out.push_str("<w:p><w:pPr><w:keepNext/><w:jc w:val=\"center\"/><w:spacing w:before=\"60\" w:after=\"40\"/></w:pPr>");
    emit_image_run(out, img, enable_pdf_raster, two_column, rels);
    out.push_str("</w:p>");
}

fn emit_image_run(
    out: &mut String,
    img: &CapturedImage,
    enable_pdf_raster: bool,
    two_column: bool,
    rels: &mut RelRegistry,
) {
    let Some((rid, cx, cy)) = rels.ensure_image(img, enable_pdf_raster, two_column) else {
        // Silently omit tiny unresolvable inline icons/emojis (<= 24pt) rather than
        // polluting prose with `[Figure: ...]`; keep fallback placeholder for real figures.
        if img.width_sp > 0 && img.width_sp <= 24 * 65_536 {
            return;
        }
        out.push_str("<w:r><w:rPr><w:i/><w:color w:val=\"666666\"/></w:rPr><w:t xml:space=\"preserve\">[Figure: ");
        push_xml_escaped(out, &img.path);
        out.push_str("]</w:t></w:r>");
        return;
    };

    let docpr_id = rels.next_docpr_id;
    rels.next_docpr_id += 1;

    out.push_str("<w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">");
    out.push_str("<wp:extent cx=\"");
    out.push_str(&cx.to_string());
    out.push_str("\" cy=\"");
    out.push_str(&cy.to_string());
    out.push_str("\"/>");
    out.push_str("<wp:effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"/>");
    out.push_str("<wp:docPr id=\"");
    out.push_str(&docpr_id.to_string());
    out.push_str("\" name=\"Picture ");
    out.push_str(&docpr_id.to_string());
    out.push_str("\"/>");
    out.push_str("<wp:cNvGraphicFramePr><a:graphicFrameLocks noChangeAspect=\"1\"/></wp:cNvGraphicFramePr>");
    out.push_str("<a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">");
    out.push_str("<pic:pic><pic:nvPicPr><pic:cNvPr id=\"");
    out.push_str(&docpr_id.to_string());
    out.push_str("\" name=\"");
    push_xml_escaped(out, &img.path);
    out.push_str("\"/><pic:cNvPicPr/></pic:nvPicPr>");
    out.push_str("<pic:blipFill><a:blip r:embed=\"");
    out.push_str(&rid);
    out.push_str("\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>");
    out.push_str("<pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"");
    out.push_str(&cx.to_string());
    out.push_str("\" cy=\"");
    out.push_str(&cy.to_string());
    out.push_str("\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr>");
    out.push_str("</pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>");
}

/// Detects `url.sty`'s math-mode URL / `\email` trick (`\url{https://...}` or `acmart`
/// `\email{user@domain.tld}` typeset as inline math symbols/text) and extracts clean
/// wrappable plain ASCII text (converting math minus `−` back to `-`).
fn try_extract_url_math_text(
    math: &crate::math_noad::CapturedMath,
    in_external_link: bool,
) -> Option<String> {
    fn collect_ascii(nodes: &[crate::math_noad::MathNode], out: &mut String, depth: u8) -> bool {
        if depth > 6 {
            return false;
        }
        for node in nodes {
            match node {
                crate::math_noad::MathNode::Symbol { text, .. }
                | crate::math_noad::MathNode::Text(text) => {
                    for ch in text.chars() {
                        if ch == '−' || ch == '–' {
                            out.push('-');
                        } else if ch.is_ascii() && !ch.is_ascii_control() {
                            out.push(ch);
                        } else {
                            return false;
                        }
                    }
                }
                crate::math_noad::MathNode::Group(ch) => {
                    if !collect_ascii(ch, out, depth + 1) {
                        return false;
                    }
                }
                _ => return false,
            }
        }
        true
    }
    if math.nodes.is_empty() {
        return None;
    }
    let mut s = String::new();
    if !collect_ascii(&math.nodes, &mut s, 0) {
        return None;
    }
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    let is_url = in_external_link
        || trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("mailto:")
        || trimmed.starts_with("ftp://")
        || trimmed.starts_with("www.");
    if is_url {
        return Some(s);
    }
    if looks_like_email_text(trimmed) {
        // TeX math mode strips spaces after commas in `\email{a@x.com, b@y.com}`;
        // restore `, ` so Word wraps multi-email lists cleanly inside narrow columns.
        let mut spaced = String::with_capacity(s.len() + 8);
        let chars: Vec<char> = s.chars().collect();
        for (i, &c) in chars.iter().enumerate() {
            spaced.push(c);
            if c == ',' && chars.get(i + 1).is_some_and(|&n| n != ' ') {
                spaced.push(' ');
            }
        }
        return Some(spaced);
    }
    None
}

fn looks_like_email_text(s: &str) -> bool {
    let bytes = s.as_bytes();
    for (idx, &b) in bytes.iter().enumerate() {
        if b == b'@' && idx > 0 && idx + 3 < bytes.len() {
            let prev = bytes[idx - 1];
            if prev.is_ascii_alphanumeric() || matches!(prev, b'_' | b'.' | b'-' | b'+' | b'}') {
                let after = &s[idx + 1..];
                let domain_end = after
                    .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '-')))
                    .unwrap_or(after.len());
                let domain = &after[..domain_end];
                if domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.') {
                    return true;
                }
            }
        }
    }
    false
}

fn build_footnotes_xml(
    arena: &DocumentArena,
    committed_footnotes: &[(u32, HandleId)],
    fn_rels: &mut RelRegistry,
) -> String {
    let mut out = String::with_capacity(4096);
    out.push_str(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:footnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
             xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"
             xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"
             xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
             xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"
             xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture">
  <w:footnote w:type="separator" w:id="-1">
    <w:p><w:r><w:separator/></w:r></w:p>
  </w:footnote>
  <w:footnote w:type="continuationSeparator" w:id="0">
    <w:p><w:r><w:continuationSeparator/></w:r></w:p>
  </w:footnote>"#,
    );

    let mut auto_num_id = 0u32;
    for &(docx_id, fn_handle) in committed_footnotes {
        out.push_str("<w:footnote w:id=\"");
        out.push_str(&docx_id.to_string());
        out.push_str("\">");
        if let Some(fn_body) = arena.footnotes.get(&fn_handle) {
            let is_custom = footnote_uses_custom_mark(fn_handle, arena);
            if !is_custom {
                auto_num_id += 1;
            }
            let id_str = if is_custom {
                docx_id.to_string()
            } else {
                auto_num_id.to_string()
            };
            let mut first = true;
            for par_id in &fn_body.par_ids {
                if let Some(par) = arena.paragraphs.get(par_id) {
                    if first && is_mark_only_footnote_par(par, arena, &id_str) {
                        continue;
                    }
                    out.push_str("<w:p><w:pPr><w:pStyle w:val=\"FootnoteText\"/></w:pPr>");
                    let mut strip_leading_num = false;
                    let mut clean_custom_prefix = false;
                    if first {
                        if !is_custom {
                            out.push_str("<w:r><w:rPr><w:rStyle w:val=\"FootnoteReference\"/></w:rPr><w:footnoteRef/></w:r><w:r><w:t xml:space=\"preserve\"> </w:t></w:r>");
                            strip_leading_num = true;
                        } else {
                            clean_custom_prefix = true;
                        }
                        first = false;
                    }
                    let mut seen_custom_sym: Option<String> = None;
                    for (inl_idx, inl) in par.inlines.iter().enumerate() {
                        if strip_leading_num {
                            match inl {
                                InlineNode::Text { text, style } => {
                                    let t = text.trim();
                                    if t.is_empty() {
                                        continue;
                                    }
                                    strip_leading_num = false;
                                    if t == id_str
                                        || (style.superscript
                                            && t.len() <= 3
                                            && (t.bytes().all(|b| b.is_ascii_digit())
                                                || matches!(t, "*" | "∗" | "†" | "‡" | "§" | "¶")))
                                    {
                                        continue;
                                    }
                                    if let Some(rest) = t.strip_prefix(&id_str)
                                        && (rest.is_empty() || rest.starts_with(' ') || rest.starts_with('.'))
                                    {
                                        let cleaned = rest.trim_start_matches(['.', ' ']);
                                        if !cleaned.is_empty() {
                                            emit_text_run(&mut out, cleaned, style, false, false, None);
                                        }
                                        continue;
                                    }
                                }
                                InlineNode::Math { math_id, .. } => {
                                    strip_leading_num = false;
                                    if arena
                                        .maths
                                        .get(math_id)
                                        .is_some_and(|m| is_footnote_mark_math(m, &id_str))
                                    {
                                        continue;
                                    }
                                }
                                _ => {
                                    strip_leading_num = false;
                                }
                            }
                        } else if clean_custom_prefix {
                            if let Some(sym) = extract_leading_footnote_mark_token(inl, arena) {
                                // Drop bogus leading `0` superscript (or spurious auto-number `1` before `*`/`†`)
                                // when another mark/text follows, and deduplicate doubled `* *` marks.
                                let has_next = inl_idx + 1 < par.inlines.len();
                                let is_digits = !sym.is_empty() && sym.bytes().all(|b| b.is_ascii_digit());
                                let next_is_custom_sym = par.inlines[inl_idx + 1..].iter().find_map(|nxt| {
                                    if matches!(nxt, InlineNode::Text { text, .. } if text.trim().is_empty()) {
                                        return None;
                                    }
                                    if let Some(ns) = extract_leading_footnote_mark_token(nxt, arena) {
                                        return Some(is_custom_footnote_symbol(&ns));
                                    }
                                    if let InlineNode::Text { text, .. } = nxt {
                                        return Some(text.trim_start().starts_with(['*', '∗', '⋆', '†', '‡', '§', '¶']));
                                    }
                                    Some(false)
                                }).unwrap_or(false);
                                if (sym == "0" && has_next) || (is_digits && next_is_custom_sym) {
                                    continue;
                                }
                                let norm_sym = if sym == "∗" || sym == "⋆" { "*".to_owned() } else { sym };
                                if let Some(ref prev) = seen_custom_sym
                                    && prev == &norm_sym
                                {
                                    continue;
                                }
                                if matches!(norm_sym.as_str(), "*" | "†" | "‡" | "§" | "¶") {
                                    seen_custom_sym = Some(norm_sym);
                                } else {
                                    clean_custom_prefix = false;
                                }
                            } else if !matches!(inl, InlineNode::Text { text, .. } if text.trim().is_empty()) {
                                clean_custom_prefix = false;
                            }
                        }
                        emit_inline(&mut out, inl, arena, fn_rels, false, false, None);
                    }
                    out.push_str("</w:p>");
                }
            }
            if first {
                out.push_str("<w:p/>");
            }
        } else {
            out.push_str("<w:p/>");
        }
        out.push_str("</w:footnote>");
    }

    out.push_str("</w:footnotes>");
    out
}

fn is_custom_footnote_symbol(s: &str) -> bool {
    matches!(s, "*" | "∗" | "⋆" | "†" | "‡" | "§" | "¶")
}

fn collect_math_plain_tokens(nodes: &[crate::math_noad::MathNode], out: &mut String, depth: u8) -> bool {
    if depth > 4 {
        return false;
    }
    for n in nodes {
        match n {
            crate::math_noad::MathNode::Text(s)
            | crate::math_noad::MathNode::Symbol { text: s, .. } => out.push_str(s),
            crate::math_noad::MathNode::Group(ch) => {
                if !collect_math_plain_tokens(ch, out, depth + 1) {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}

fn footnote_uses_custom_mark(fn_handle: HandleId, arena: &DocumentArena) -> bool {
    let Some(fn_body) = arena.footnotes.get(&fn_handle) else {
        return false;
    };
    if fn_body.custom_mark {
        return true;
    }
    // Horizontal-mode `\blfootnote` / `\whitefootnote` / `\footnotetext[*]{...}`:
    // detect when the footnote body itself begins with a symbol mark (`*`, `∗`, `⋆`, `†`, `‡`, `§`, `¶`),
    // possibly preceded by an auto-numbered digit mark (`0`, `1`) from `\whitefootnote`/`\footnotetext`.
    for par_id in &fn_body.par_ids {
        let Some(par) = arena.paragraphs.get(par_id) else {
            continue;
        };
        for inl in &par.inlines {
            if let Some(sym) = extract_leading_footnote_mark_token(inl, arena) {
                if is_custom_footnote_symbol(&sym) {
                    return true;
                }
                if !sym.is_empty() && sym.bytes().all(|b| b.is_ascii_digit()) {
                    continue;
                }
                return false;
            }
            match inl {
                InlineNode::Text { text, .. } => {
                    let t = text.trim_start();
                    if t.is_empty() {
                        continue;
                    }
                    return t.starts_with(['*', '∗', '⋆', '†', '‡', '§', '¶']);
                }
                _ => return false,
            }
        }
    }
    false
}

fn extract_leading_footnote_mark_token(inl: &InlineNode, arena: &DocumentArena) -> Option<String> {
    match inl {
        InlineNode::Text { text, style } => {
            let t = text.trim();
            if style.superscript
                && !t.is_empty()
                && t.len() <= 3
                && (t.bytes().all(|b| b.is_ascii_digit()) || is_custom_footnote_symbol(t))
            {
                Some(t.to_owned())
            } else {
                None
            }
        }
        InlineNode::Math { math_id, .. } => {
            let m = arena.maths.get(math_id)?;
            if m.nodes.len() == 1 {
                if let crate::math_noad::MathNode::Scripts {
                    base,
                    sub: None,
                    sup: Some(sup),
                    ..
                } = &m.nodes[0]
                {
                    let mut base_txt = String::new();
                    if !collect_math_plain_tokens(std::slice::from_ref(base.as_ref()), &mut base_txt, 0)
                        || !base_txt.trim().is_empty()
                    {
                        return None;
                    }
                    let mut txt = String::new();
                    if !collect_math_plain_tokens(sup, &mut txt, 0) {
                        return None;
                    }
                    let t = txt.trim();
                    if !t.is_empty()
                        && t.len() <= 3
                        && (t.bytes().all(|b| b.is_ascii_digit()) || is_custom_footnote_symbol(t))
                    {
                        return Some(t.to_owned());
                    }
                } else {
                    let mut txt = String::new();
                    if collect_math_plain_tokens(&m.nodes, &mut txt, 0) {
                        let t = txt.trim();
                        if is_custom_footnote_symbol(t) {
                            return Some(t.to_owned());
                        }
                    }
                }
            }
            None
        }
        _ => None,
    }
}

fn is_mark_only_footnote_par(
    par: &CapturedParagraph,
    arena: &DocumentArena,
    id_str: &str,
) -> bool {
    let mut saw_any = false;
    for inl in &par.inlines {
        match inl {
            InlineNode::Text { text, style } => {
                let t = text.trim();
                if t.is_empty() {
                    continue;
                }
                saw_any = true;
                let is_mark = t == id_str
                    || (style.superscript
                        && t.len() <= 3
                        && (t.bytes().all(|b| b.is_ascii_digit())
                            || matches!(t, "*" | "∗" | "†" | "‡" | "§" | "¶")));
                if !is_mark {
                    return false;
                }
            }
            InlineNode::Math { math_id, .. } => {
                saw_any = true;
                if !arena
                    .maths
                    .get(math_id)
                    .is_some_and(|m| is_footnote_mark_math(m, id_str))
                {
                    return false;
                }
            }
            _ => return false,
        }
    }
    !saw_any || par.inlines.len() <= 2
}

fn is_footnote_mark_math(math: &crate::math_noad::CapturedMath, id_str: &str) -> bool {
    if math.nodes.len() != 1 {
        return false;
    }
    if let crate::math_noad::MathNode::Scripts {
        base,
        sub: None,
        sup: Some(sup),
        ..
    } = &math.nodes[0]
    {
        let base_empty = match base.as_ref() {
            crate::math_noad::MathNode::Text(s) => s.trim().is_empty(),
            crate::math_noad::MathNode::Group(v) => v.is_empty(),
            _ => false,
        };
        if !base_empty {
            return false;
        }
        let mut txt = String::new();
        for n in sup {
            match n {
                crate::math_noad::MathNode::Text(s)
                | crate::math_noad::MathNode::Symbol { text: s, .. } => txt.push_str(s),
                _ => return false,
            }
        }
        let t = txt.trim();
        let is_short_digits =
            !t.is_empty() && t.len() <= 3 && t.bytes().all(|b| b.is_ascii_digit());
        return t == id_str || is_short_digits || matches!(t, "*" | "∗" | "†" | "‡" | "§" | "¶");
    }
    false
}

fn build_part_rels_xml(rels: &RelRegistry) -> String {
    let mut out = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
    );
    for (rid, rel_type, target, is_ext) in &rels.rels {
        out.push_str("\n  <Relationship Id=\"");
        out.push_str(rid);
        out.push_str("\" Type=\"");
        out.push_str(rel_type);
        out.push_str("\" Target=\"");
        push_xml_escaped(&mut out, target);
        out.push('"');
        if *is_ext {
            out.push_str(" TargetMode=\"External\"");
        }
        out.push_str("/>");
    }
    out.push_str("\n</Relationships>\n");
    out
}

fn build_content_types_xml(rels: &RelRegistry, has_footnotes: bool) -> String {
    let mut out = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>"#,
    );
    if rels.has_png {
        out.push_str("\n  <Default Extension=\"png\" ContentType=\"image/png\"/>");
    }
    if rels.has_jpeg {
        out.push_str("\n  <Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/>");
    }
    out.push_str(
        r#"
  <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
  <Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>
  <Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/>
  <Override PartName="/word/settings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"/>"#,
    );
    if has_footnotes {
        out.push_str(
            "\n  <Override PartName=\"/word/footnotes.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml\"/>",
        );
    }
    out.push_str("\n</Types>\n");
    out
}

fn root_rels_xml() -> &'static str {
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
</Relationships>
"#
}

fn build_document_rels_xml(rels: &RelRegistry, has_footnotes: bool) -> String {
    let mut out = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
  <Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering" Target="numbering.xml"/>
  <Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings" Target="settings.xml"/>"#,
    );
    if has_footnotes {
        out.push_str(
            "\n  <Relationship Id=\"rId4\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes\" Target=\"footnotes.xml\"/>",
        );
    }
    for (rid, rel_type, target, is_ext) in &rels.rels {
        out.push_str("\n  <Relationship Id=\"");
        out.push_str(rid);
        out.push_str("\" Type=\"");
        out.push_str(rel_type);
        out.push_str("\" Target=\"");
        push_xml_escaped(&mut out, target);
        out.push('"');
        if *is_ext {
            out.push_str(" TargetMode=\"External\"");
        }
        out.push_str("/>");
    }
    out.push_str("\n</Relationships>\n");
    out
}

fn sanitize_bookmark_name(raw: &str) -> String {
    let mut s = String::with_capacity(raw.len().min(40));
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            s.push(ch);
        } else {
            s.push('_');
        }
        if s.len() >= 38 {
            break;
        }
    }
    if s.is_empty() || s.as_bytes()[0].is_ascii_digit() {
        format!("bm_{s}")
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math_noad::{MATH_OP_SYMBOL, MathTreeBuilder};

    #[test]
    fn extracts_acmart_math_mode_email_list_with_comma_spacing() {
        let mut b = MathTreeBuilder::new(1, false);
        for ch in "a@foo.edu,b@bar.org".bytes() {
            b.push_op(MATH_OP_SYMBOL, ch as u32, 16 << 8, "cmr10");
        }
        let m = b.finish();
        assert_eq!(
            try_extract_url_math_text(&m, false).as_deref(),
            Some("a@foo.edu, b@bar.org")
        );

        let mut math_only = MathTreeBuilder::new(2, false);
        for ch in "x+y=z".bytes() {
            math_only.push_op(MATH_OP_SYMBOL, ch as u32, (16 << 8) | 1, "cmmi10");
        }
        assert_eq!(try_extract_url_math_text(&math_only.finish(), false), None);
    }

    #[test]
    fn degrades_plain_empty_base_inline_scripts_to_native_vert_align() {
        use crate::math_noad::{
            MATH_OP_FRAC_DEN, MATH_OP_FRAC_END, MATH_OP_FRAC_START, MATH_OP_SUB_END,
            MATH_OP_SUB_START, MATH_OP_SUP_END, MATH_OP_SUP_START, MATH_OP_TEXT,
        };

        let mut arena = DocumentArena::default();

        // 1. $^{1,*}$ -> native Word superscript run "1,*" (normalizing U+2217 `∗` to `*`)
        let mut b1 = MathTreeBuilder::new(10, false);
        b1.push_op(MATH_OP_SUP_START, 0, 0, "");
        b1.push_op(MATH_OP_SYMBOL, b'1' as u32, 16 << 8, "cmr10");
        b1.push_op(MATH_OP_SYMBOL, 0x3B, (22 << 8) | 1, "cmmi10"); // `,`
        b1.push_op(MATH_OP_SYMBOL, 0x03, (18 << 8) | 2, "cmsy10"); // `∗`
        b1.push_op(MATH_OP_SUP_END, 0, 0, "");
        let m1 = b1.finish();
        assert_eq!(
            try_extract_plain_empty_base_script(&m1, &arena),
            Some(PlainEmptyBaseScript {
                text: "1,*".to_owned(),
                is_sup: true,
                bold: false,
                italic: false,
            })
        );
        arena.maths.insert(10, m1);

        let mut rels = RelRegistry::new();
        let mut xml = String::new();
        emit_inline(
            &mut xml,
            &InlineNode::Math {
                math_id: 10,
                is_display: false,
                vshift_sp: 0,
            },
            &arena,
            &mut rels,
            false,
            false,
            None,
        );
        assert_eq!(
            xml,
            "<w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:t xml:space=\"preserve\">1,*</w:t></w:r>"
        );

        // 2. $^{\dagger}$ and \textsuperscript{1,a,✉} -> native superscript
        let mut b2 = MathTreeBuilder::new(11, false);
        b2.push_op(MATH_OP_SUP_START, 0, 0, "");
        b2.push_op(MATH_OP_SYMBOL, 0x79, (18 << 8) | 2, "cmsy10"); // `†`
        b2.push_op(MATH_OP_SUP_END, 0, 0, "");
        assert_eq!(
            try_extract_plain_empty_base_script(&b2.finish(), &arena).map(|s| (s.text, s.is_sup)),
            Some(("†".to_owned(), true))
        );

        let mut b3 = MathTreeBuilder::new(12, false);
        b3.push_op(MATH_OP_SUP_START, 0, 0, "");
        b3.push_op(MATH_OP_TEXT, 0, 0, "1,a,✉");
        b3.push_op(MATH_OP_SUP_END, 0, 0, "");
        assert_eq!(
            try_extract_plain_empty_base_script(&b3.finish(), &arena).map(|s| (s.text, s.is_sup)),
            Some(("1,a,✉".to_owned(), true))
        );

        // 3. $_2$ -> native subscript
        let mut b4 = MathTreeBuilder::new(13, false);
        b4.push_op(MATH_OP_SUB_START, 0, 0, "");
        b4.push_op(MATH_OP_SYMBOL, b'2' as u32, 16 << 8, "cmr10");
        b4.push_op(MATH_OP_SUB_END, 0, 0, "");
        assert_eq!(
            try_extract_plain_empty_base_script(&b4.finish(), &arena).map(|s| (s.text, s.is_sup)),
            Some(("2".to_owned(), false))
        );

        // 4. Non-empty base $x^2$, multi-node ${}^{14}\mathrm{C}$, stacked ${}_a^b$,
        //    nested fraction $^{\frac{1}{2}}$, and blackboard-bold $^{\mathbb{R}}$ must stay OMML
        let mut non_empty = MathTreeBuilder::new(14, false);
        non_empty.push_op(MATH_OP_SYMBOL, b'x' as u32, (16 << 8) | 1, "cmmi10");
        non_empty.push_op(MATH_OP_SUP_START, 0, 0, "");
        non_empty.push_op(MATH_OP_SYMBOL, b'2' as u32, 16 << 8, "cmr10");
        non_empty.push_op(MATH_OP_SUP_END, 0, 0, "");
        assert_eq!(try_extract_plain_empty_base_script(&non_empty.finish(), &arena), None);

        let mut isotope = MathTreeBuilder::new(15, false);
        isotope.push_op(MATH_OP_SUP_START, 0, 0, "");
        isotope.push_op(MATH_OP_SYMBOL, b'1' as u32, 16 << 8, "cmr10");
        isotope.push_op(MATH_OP_SYMBOL, b'4' as u32, 16 << 8, "cmr10");
        isotope.push_op(MATH_OP_SUP_END, 0, 0, "");
        isotope.push_op(MATH_OP_SYMBOL, b'C' as u32, 16 << 8, "cmr10");
        assert_eq!(try_extract_plain_empty_base_script(&isotope.finish(), &arena), None);

        let mut subsup = MathTreeBuilder::new(16, false);
        subsup.push_op(MATH_OP_SUB_START, 0, 0, "");
        subsup.push_op(MATH_OP_SYMBOL, b'a' as u32, (16 << 8) | 1, "cmmi10");
        subsup.push_op(MATH_OP_SUB_END, 0, 0, "");
        subsup.push_op(MATH_OP_SUP_START, 0, 0, "");
        subsup.push_op(MATH_OP_SYMBOL, b'b' as u32, (16 << 8) | 1, "cmmi10");
        subsup.push_op(MATH_OP_SUP_END, 0, 0, "");
        assert_eq!(try_extract_plain_empty_base_script(&subsup.finish(), &arena), None);

        let mut frac_sup = MathTreeBuilder::new(17, false);
        frac_sup.push_op(MATH_OP_SUP_START, 0, 0, "");
        frac_sup.push_op(MATH_OP_FRAC_START, 65536, 0, "");
        frac_sup.push_op(MATH_OP_SYMBOL, b'1' as u32, 16 << 8, "cmr10");
        frac_sup.push_op(MATH_OP_FRAC_DEN, 0, 0, "");
        frac_sup.push_op(MATH_OP_SYMBOL, b'2' as u32, 16 << 8, "cmr10");
        frac_sup.push_op(MATH_OP_FRAC_END, 0, 0, "");
        frac_sup.push_op(MATH_OP_SUP_END, 0, 0, "");
        assert_eq!(try_extract_plain_empty_base_script(&frac_sup.finish(), &arena), None);

        let mut bb_sup = MathTreeBuilder::new(18, false);
        bb_sup.push_op(MATH_OP_SUP_START, 0, 0, "");
        bb_sup.push_op(MATH_OP_SYMBOL, b'R' as u32, 16 << 8, "msbm10");
        bb_sup.push_op(MATH_OP_SUP_END, 0, 0, "");
        assert_eq!(try_extract_plain_empty_base_script(&bb_sup.finish(), &arena), None);

        // 5. Inline symbol math inside a raised hbox (LaTeX2e 2026+ `\textsuperscript{2,$\dagger$}`)
        let mut boxed_dag = MathTreeBuilder::new(19, false);
        boxed_dag.push_op(MATH_OP_SYMBOL, 0x79, (18 << 8) | 2, "cmsy10"); // `†`
        arena.maths.insert(19, boxed_dag.finish());
        let mut dag_xml = String::new();
        emit_inline(
            &mut dag_xml,
            &InlineNode::Math {
                math_id: 19,
                is_display: false,
                vshift_sp: -237_825,
            },
            &arena,
            &mut rels,
            false,
            false,
            None,
        );
        assert_eq!(
            dag_xml,
            "<w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:t xml:space=\"preserve\">†</w:t></w:r>"
        );
    }

    #[test]
    fn emits_explicit_paragraph_alignment_overrides() {
        let arena = DocumentArena::default();
        let mut rels = RelRegistry::new();

        // Left-aligned Author overrides Author style's centered default
        let mut left_author = CapturedParagraph::new(
            1,
            BlockRole::Author,
            "document".to_owned(),
            "@author".to_owned(),
            12 * 65536,
            false,
        );
        left_author.align = ParAlign::Left;
        left_author.inlines.push(InlineNode::Text {
            text: "last first".to_owned(),
            style: RunStyle::default(),
        });
        let mut xml = String::new();
        emit_paragraph(
            &mut xml,
            &left_author,
            &arena,
            &mut rels,
            None,
            false,
            None,
            None,
            false,
            &[],
        );
        assert!(
            xml.contains("<w:pStyle w:val=\"Author\"/><w:jc w:val=\"left\"/>"),
            "expected left jc override on Author:\n{xml}"
        );

        // Centered Author matches Author style default -> no redundant <w:jc>
        let mut center_author = left_author.clone();
        center_author.align = ParAlign::Center;
        let mut xml_c = String::new();
        emit_paragraph(
            &mut xml_c,
            &center_author,
            &arena,
            &mut rels,
            None,
            false,
            None,
            None,
            false,
            &[],
        );
        assert!(
            !xml_c.contains("<w:jc"),
            "unexpected redundant jc on centered Author:\n{xml_c}"
        );

        // Right-aligned body paragraph emits <w:jc w:val="right"/>
        let mut right_par = CapturedParagraph::new(
            2,
            BlockRole::Paragraph,
            "flushright".to_owned(),
            String::new(),
            10 * 65536,
            false,
        );
        right_par.align = ParAlign::Right;
        right_par.inlines.push(InlineNode::Text {
            text: "Signature".to_owned(),
            style: RunStyle::default(),
        });
        let mut xml_r = String::new();
        emit_paragraph(
            &mut xml_r,
            &right_par,
            &arena,
            &mut rels,
            None,
            false,
            None,
            None,
            false,
            &[],
        );
        assert!(
            xml_r.contains("<w:pPr><w:jc w:val=\"right\"/></w:pPr>"),
            "expected right jc on flushright paragraph:\n{xml_r}"
        );
    }
}
