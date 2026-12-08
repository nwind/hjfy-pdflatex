//! Intermediate Representation (IR) for `hjfy-docx`.
//!
//! All TeX pre-layout captures (paragraphs, restricted cells, math `noad` trees,
//! `\halign` tables, footnotes, and images) are stored in an arena keyed by a
//! 32-bit `HandleId`. Only handles whose zero-width whatsit anchors reach
//! `pdfshipout()` are committed into the final DOCX document.

pub type HandleId = u32;

/// Anchor kinds stored inside zero-width `HJFY_DOCX_ANCHOR_SUBTYPE` whatsit nodes.
pub const ANCHOR_PAR: u8 = 1;
pub const ANCHOR_MATH: u8 = 2;
pub const ANCHOR_TABLE_START: u8 = 3;
pub const ANCHOR_TABLE_END: u8 = 4;
pub const ANCHOR_FOOTNOTE: u8 = 5;
pub const ANCHOR_IMAGE: u8 = 6;
pub const ANCHOR_DISPLAY_MATH_END: u8 = 7;

/// Inline character run formatting derived from TeX NFSS + font metrics.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunStyle {
    pub bold: bool,
    pub italic: bool,
    pub monospace: bool,
    pub small_caps: bool,
    pub font_size_half_pt: Option<u32>,
    pub color_hex: Option<String>,
    pub superscript: bool,
    pub subscript: bool,
    /// Transient vertical box shift in TeX scaled points (`< 0` = `\raise`, `> 0` = `\lower`),
    /// resolved to `superscript` / `subscript` during `refine_paragraph_post_capture`.
    pub vshift_sp: i32,
}

impl RunStyle {
    pub fn from_nfss(
        nfss_family: &str,
        nfss_series: &str,
        nfss_shape: &str,
        tex_font_name: &str,
        font_size_sp: i32,
    ) -> Self {
        let fam_l = nfss_family.to_ascii_lowercase();
        let ser_l = nfss_series.to_ascii_lowercase();
        let shp_l = nfss_shape.to_ascii_lowercase();
        let tfn_l = tex_font_name
            .trim_end_matches("#t1")
            .to_ascii_lowercase();

        let bold = ser_l.contains('b')
            || tfn_l.contains("bx")
            || tfn_l.contains("bf")
            || tfn_l.contains("bold")
            || tfn_l.contains("tb-")
            || tfn_l.contains("tbi-")
            || tfn_l.contains("mb-")
            || tfn_l.contains("bi-")
            || tfn_l.contains("-bd")
            || tfn_l.contains("ptmb")
            || tfn_l.contains("phvb")
            || tfn_l.contains("pplb")
            || tfn_l.contains("ecbi")
            || tfn_l.contains("ecbl")
            || tfn_l.ends_with("b8t")
            || tfn_l.ends_with("b7t")
            || tfn_l.ends_with("bi8t")
            || tfn_l.ends_with("bi7t");
        let italic = shp_l == "it"
            || shp_l == "sl"
            || shp_l == "scit"
            || shp_l == "scsl"
            || tfn_l.contains("italic")
            || tfn_l.contains("oblique")
            || tfn_l.contains("cmti")
            || tfn_l.contains("cmsl")
            || tfn_l.contains("cmbi")
            || tfn_l.contains("ecti")
            || tfn_l.contains("ecsl")
            || tfn_l.contains("ecbi")
            || tfn_l.contains("lmti")
            || tfn_l.contains("lmsl")
            || tfn_l.contains("lmbi")
            || tfn_l.contains("ptmri")
            || tfn_l.contains("ptmbi")
            || tfn_l.contains("ptmro")
            || tfn_l.contains("phvro")
            || tfn_l.contains("phvbo")
            || tfn_l.contains("pplri")
            || tfn_l.contains("pplbi")
            || tfn_l.contains("ti-")
            || tfn_l.contains("tbi-")
            || tfn_l.contains("-it")
            || tfn_l.contains("-sl")
            || tfn_l.contains("ri8t")
            || tfn_l.contains("ro8t")
            || tfn_l.contains("bi8t")
            || tfn_l.contains("ri7t")
            || tfn_l.contains("bi7t")
            || tfn_l.ends_with("ti")
            || tfn_l.ends_with("tbi")
            || tfn_l.ends_with("ri")
            || tfn_l.ends_with("sl");
        let monospace = fam_l.contains("tt")
            || fam_l.contains("mono")
            || fam_l.contains("pcr")
            || fam_l.contains("zi4")
            || tfn_l.contains("cmtt")
            || tfn_l.contains("ectt")
            || tfn_l.contains("lmtt")
            || tfn_l.contains("lmvtt")
            || tfn_l.contains("txtt")
            || tfn_l.contains("pxtt")
            || tfn_l.contains("pcrr")
            || tfn_l.contains("zi4")
            || tfn_l.contains("inconsolata")
            || tfn_l.contains("beramono")
            || tfn_l.contains("mono")
            || tfn_l.contains("courier");
        let small_caps = shp_l == "sc" || shp_l == "scit" || tfn_l.contains("csc") || tfn_l.contains("-sc-");

        // 1 TeX pt = 65536 sp; Word w:sz is in half-points (10pt = 20).
        let font_size_half_pt = if font_size_sp > 0 {
            let hp = ((font_size_sp as i64) * 2 + 32768) / 65536;
            if (10..=144).contains(&hp) {
                Some(hp as u32)
            } else {
                None
            }
        } else {
            None
        };

        Self {
            bold,
            italic,
            monospace,
            small_caps,
            font_size_half_pt,
            color_hex: None,
            superscript: false,
            subscript: false,
            vshift_sp: 0,
        }
    }
}

/// Target for an inline hyperlink (external URI or internal bookmark).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkTarget {
    External(String),
    Internal(String),
}

/// Inline element inside a paragraph or table cell.
#[derive(Debug, Clone, PartialEq)]
pub enum InlineNode {
    Text {
        text: String,
        style: RunStyle,
    },
    Math {
        math_id: HandleId,
        is_display: bool,
        /// Non-zero when the inline math sits inside a raised (`< 0`) or lowered (`> 0`) TeX hbox
        /// (e.g. LaTeX2e 2026+ `\textsuperscript{2,$\dagger$}`).
        vshift_sp: i32,
    },
    Image {
        image_id: HandleId,
    },
    FootnoteRef {
        footnote_id: HandleId,
    },
    Hyperlink {
        target: LinkTarget,
        children: Vec<InlineNode>,
    },
    LineBreak,
}

/// Semantic role of a top-level or nested block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockRole {
    Paragraph,
    Title,
    Author,
    Date,
    AbstractTitle,
    AbstractBody,
    Heading(u8),
    ListItem { ordered: bool, level: u8 },
    ListContinuation { level: u8 },
    Caption,
    Quote,
    CodeBlock,
    BibliographyItem,
}

/// Paragraph horizontal alignment detected from TeX `\leftskip` / `\rightskip` glue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ParAlign {
    #[default]
    Default,
    Left,
    Center,
    Right,
}

impl ParAlign {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Left,
            2 => Self::Center,
            3 => Self::Right,
            _ => Self::Default,
        }
    }
}

/// A captured pre-linebreak paragraph (or restricted horizontal cell list).
#[derive(Debug, Clone)]
pub struct CapturedParagraph {
    pub id: HandleId,
    pub role: BlockRole,
    pub env_name: String,
    pub macro_chain: String,
    pub font_size_sp: i32,
    pub list_depth: u8,
    pub align: ParAlign,
    pub is_restricted_cell: bool,
    pub inlines: Vec<InlineNode>,
    pub bookmarks: Vec<String>,
    /// Active hyperlink builder state while streaming from C.
    pub(crate) active_link: Option<(LinkTarget, Vec<InlineNode>)>,
    /// Pending TeX `\accent` character code awaiting its base character.
    pub(crate) pending_accent: Option<(u32, String)>,
}

impl CapturedParagraph {
    pub fn new(
        id: HandleId,
        role: BlockRole,
        env_name: String,
        macro_chain: String,
        font_size_sp: i32,
        is_restricted_cell: bool,
    ) -> Self {
        Self {
            id,
            role,
            env_name,
            macro_chain,
            font_size_sp,
            list_depth: 0,
            align: ParAlign::Default,
            is_restricted_cell,
            inlines: Vec::new(),
            bookmarks: Vec::new(),
            active_link: None,
            pending_accent: None,
        }
    }

    pub fn push_inline(&mut self, node: InlineNode) {
        let target = if let Some((_, ref mut children)) = self.active_link {
            children
        } else {
            &mut self.inlines
        };

        if let InlineNode::Text { text, style } = node {
            if text.is_empty() {
                return;
            }
            if let Some(InlineNode::Text {
                text: prev_text,
                style: prev_style,
            }) = target.last_mut()
                && prev_style == &style
            {
                prev_text.push_str(&text);
                return;
            }
            target.push(InlineNode::Text { text, style });
        } else {
            target.push(node);
        }
    }

    pub fn start_link(&mut self, target: LinkTarget) {
        self.end_link();
        self.active_link = Some((target, Vec::new()));
    }

    pub fn end_link(&mut self) {
        if let Some((target, children)) = self.active_link.take()
            && !children.is_empty()
        {
            self.inlines.push(InlineNode::Hyperlink { target, children });
        }
    }

    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        for node in &self.inlines {
            collect_inline_text(node, &mut out);
        }
        out
    }

    pub fn is_effectively_empty(&self) -> bool {
        for node in &self.inlines {
            match node {
                InlineNode::Text { text, .. } => {
                    if !text.trim().is_empty() {
                        return false;
                    }
                }
                InlineNode::Math { .. }
                | InlineNode::Image { .. }
                | InlineNode::FootnoteRef { .. } => return false,
                InlineNode::Hyperlink { children, .. } => {
                    if !children.is_empty() {
                        return false;
                    }
                }
                InlineNode::LineBreak => {}
            }
        }
        true
    }
}

fn collect_inline_text(node: &InlineNode, out: &mut String) {
    match node {
        InlineNode::Text { text, .. } => out.push_str(text),
        InlineNode::Hyperlink { children, .. } => {
            for c in children {
                collect_inline_text(c, out);
            }
        }
        InlineNode::LineBreak => out.push('\n'),
        _ => {}
    }
}

/// Cell horizontal alignment detected from `\halign` glue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CellAlign {
    #[default]
    Left,
    Center,
    Right,
}

impl CellAlign {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Center,
            2 => Self::Right,
            _ => Self::Left,
        }
    }
}

/// One cell in a captured `\halign` table.
#[derive(Debug, Clone)]
pub struct CapturedTableCell {
    pub colspan: u16,
    pub align: CellAlign,
    /// Paragraph / math / nested table handles inside this cell.
    pub block_handles: Vec<(u8, HandleId)>,
}

/// One row in a captured `\halign` table.
#[derive(Debug, Clone, Default)]
pub struct CapturedTableRow {
    pub cells: Vec<CapturedTableCell>,
    pub top_rule_sp: i32,
    pub bottom_rule_sp: i32,
}

/// A captured `\halign` table (or display math alignment like `amsmath` `align`).
#[derive(Debug, Clone)]
pub struct CapturedTable {
    pub id: HandleId,
    pub env_name: String,
    pub is_math_align: bool,
    pub rows: Vec<CapturedTableRow>,
    pub(crate) pending_top_rule_sp: i32,
}

/// Captured image asset metadata from `scanimage` / `pdf_refximage_node`.
#[derive(Debug, Clone)]
pub struct CapturedImage {
    pub id: HandleId,
    pub path: String,
    /// Mirrors `pdftexdir/image.h`: 1=PDF, 2=PNG, 3=JPG, 4=TIF, 5=JBIG2.
    pub img_type: u8,
    pub page_num: i32,
    pub width_sp: i32,
    pub height_sp: i32,
}

/// Captured footnote body.
#[derive(Debug, Clone)]
pub struct CapturedFootnote {
    pub id: HandleId,
    pub par_ids: Vec<HandleId>,
    /// True for vertical-mode unnumbered/symbolic footnotes (`\thanks`, `\footnotetext`,
    /// `\blfootnote`, AAAI copyright notices) that carry their own marker (`*`, `†`, `‡`, or none)
    /// and should use `<w:footnoteReference w:customMarkFollows="1"/>` in OOXML.
    pub custom_mark: bool,
}

/// Final committed top-level document block after `pdfshipout()` filtering.
#[derive(Debug, Clone)]
pub enum CommittedBlock {
    Paragraph(HandleId),
    DisplayMath {
        math_id: HandleId,
        eqno: Option<String>,
    },
    Table(HandleId),
    Image(HandleId),
    VmodeFootnote(HandleId),
}
