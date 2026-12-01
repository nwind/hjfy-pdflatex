//! TeX `mlist` (`noad` tree) AST and streaming builder driven by C-side
//! traversal right before `mlisttohlist()`.

use crate::math_font_map::{MathVariant, decode_delimiter, decode_math_accent, decode_math_char};

/// Streaming opcodes sent from `hjfy_docx_capture_mlist` in C.
pub const MATH_OP_SYMBOL: u8 = 1; // a=char_code, b=(noad_type<<8)|fam, str=tex_font_name
pub const MATH_OP_TEXT: u8 = 2; // str=utf8 text (from sub_box: \text{...}, CJK math box)
pub const MATH_OP_SUB_START: u8 = 3;
pub const MATH_OP_SUB_END: u8 = 4;
pub const MATH_OP_SUP_START: u8 = 5;
pub const MATH_OP_SUP_END: u8 = 6;
pub const MATH_OP_FRAC_START: u8 = 7; // a=thickness_sp (0=noBar), b=0
pub const MATH_OP_FRAC_DEN: u8 = 8;
pub const MATH_OP_FRAC_DELIMS: u8 = 9; // a=(lfam<<8)|lcode, b=(rfam<<8)|rcode, str="lfont|rfont"
pub const MATH_OP_FRAC_END: u8 = 10;
pub const MATH_OP_RADICAL_START: u8 = 11;
pub const MATH_OP_RADICAL_END: u8 = 12;
pub const MATH_OP_ACCENT_START: u8 = 13; // a=code, b=fam, str=tex_font_name
pub const MATH_OP_ACCENT_END: u8 = 14;
pub const MATH_OP_OVER_START: u8 = 15;
pub const MATH_OP_OVER_END: u8 = 16;
pub const MATH_OP_UNDER_START: u8 = 17;
pub const MATH_OP_UNDER_END: u8 = 18;
pub const MATH_OP_LEFT_DELIM: u8 = 19; // a=code, b=fam, str=tex_font_name
pub const MATH_OP_RIGHT_DELIM: u8 = 20; // a=code, b=fam, str=tex_font_name
pub const MATH_OP_GROUP_START: u8 = 21;
pub const MATH_OP_GROUP_END: u8 = 22;
pub const MATH_OP_OP_LIMITS: u8 = 23; // a=subtype (0=normal,1=limits,2=nolimits)
pub const MATH_OP_MATRIX_START: u8 = 24;
pub const MATH_OP_MATRIX_ROW_START: u8 = 25;
pub const MATH_OP_MATRIX_CELL_START: u8 = 26;
pub const MATH_OP_MATRIX_CELL_END: u8 = 27;
pub const MATH_OP_MATRIX_ROW_END: u8 = 28;
pub const MATH_OP_MATRIX_END: u8 = 29;
pub const MATH_OP_EQNO: u8 = 30; // str=equation number text e.g. "(1)"
pub const MATH_OP_TABLE_REF: u8 = 31; // a=tbl_id (captured \halign inside math: aligned/split/matrix/cases)
pub const MATH_OP_MATH_REF: u8 = 32; // a=math_id (nested inline math inside sub_box: fleqn equation, \boxed, \colorbox)
pub const MATH_OP_GROUPCHR_START: u8 = 33; // a=0 underbrace (⏟), a=1 overbrace (⏞)
pub const MATH_OP_GROUPCHR_END: u8 = 34;
pub const MATH_OP_RADICAL_JOIN: u8 = 35; // joins preceding \rootbox degree with following \sqrt{}

/// High-level semantic Math AST ready for OMML emission.
#[derive(Debug, Clone, PartialEq)]
pub enum MathNode {
    Symbol {
        text: String,
        variant: MathVariant,
        is_large_op: bool,
        limits_mode: u8,
    },
    Text(String),
    Group(Vec<MathNode>),
    Scripts {
        base: Box<MathNode>,
        sub: Option<Vec<MathNode>>,
        sup: Option<Vec<MathNode>>,
        /// Non-zero when attached to an `op_noad`: `0x80` = normal, `0x81` = `\limits`, `0x82` = `\nolimits`.
        limits_mode: u8,
    },
    Fraction {
        num: Vec<MathNode>,
        den: Vec<MathNode>,
        no_bar: bool,
        left_delim: Option<String>,
        right_delim: Option<String>,
    },
    Radical {
        radicand: Vec<MathNode>,
        degree: Option<Vec<MathNode>>,
    },
    Accent {
        accent_char: String,
        base: Vec<MathNode>,
    },
    Bar {
        base: Vec<MathNode>,
        is_over: bool,
    },
    /// Grouping brace (`\underbrace` / `\overbrace`) mapped to OMML `<m:groupChr>`.
    GroupChr {
        base: Vec<MathNode>,
        is_over: bool,
    },
    Delimiter {
        left: Option<String>,
        right: Option<String>,
        body: Vec<MathNode>,
    },
    Matrix {
        rows: Vec<Vec<Vec<MathNode>>>,
    },
    /// Reference to a captured `CapturedTable` inside math (e.g. `\begin{aligned}`,
    /// `\begin{split}`, `\begin{gathered}`, `\begin{pmatrix}`, `\begin{cases}`).
    TableRef(u32),
    /// Reference to a nested `CapturedMath` inside a math `sub_box` (e.g. `amsmath` `[fleqn]`
    /// `\begin{equation}` wrapper `\hbox{$\displaystyle ...$ (8)}`, `\boxed{...}`, `\colorbox`).
    MathRef(u32),
    /// Internal marker emitted between LaTeX `\r@@t`'s raised `\rootbox` degree and its `\sqrt{...}`.
    RadicalJoin,
}

/// Complete captured math formula (inline or display).
#[derive(Debug, Clone)]
pub struct CapturedMath {
    pub id: u32,
    pub is_display: bool,
    pub nodes: Vec<MathNode>,
    pub eqno: Option<String>,
}

enum BuilderFrame {
    Root(Vec<MathNode>),
    Group(Vec<MathNode>),
    Sub {
        nodes: Vec<MathNode>,
        limits_mode: u8,
    },
    Sup {
        nodes: Vec<MathNode>,
        limits_mode: u8,
    },
    FracNum {
        no_bar: bool,
        left_delim: Option<String>,
        right_delim: Option<String>,
        num: Vec<MathNode>,
    },
    FracDen {
        no_bar: bool,
        left_delim: Option<String>,
        right_delim: Option<String>,
        num: Vec<MathNode>,
        den: Vec<MathNode>,
    },
    Radical(Vec<MathNode>),
    Accent {
        accent_char: String,
        base: Vec<MathNode>,
    },
    Bar {
        is_over: bool,
        base: Vec<MathNode>,
    },
    GroupChr {
        is_over: bool,
        base: Vec<MathNode>,
    },
    Delim {
        left: Option<String>,
        body: Vec<MathNode>,
    },
    Matrix {
        rows: Vec<Vec<Vec<MathNode>>>,
    },
    MatrixRow {
        cells: Vec<Vec<MathNode>>,
    },
    MatrixCell(Vec<MathNode>),
}

/// Stateful builder reconstructing a nested `MathNode` tree from C opcodes.
pub struct MathTreeBuilder {
    id: u32,
    is_display: bool,
    eqno: Option<String>,
    pending_limits_mode: u8,
    stack: Vec<BuilderFrame>,
}

impl MathTreeBuilder {
    pub fn new(id: u32, is_display: bool) -> Self {
        Self {
            id,
            is_display,
            eqno: None,
            pending_limits_mode: 0,
            stack: vec![BuilderFrame::Root(Vec::new())],
        }
    }

    pub fn push_op(&mut self, tag: u8, a: u32, b: u32, s: &str) {
        match tag {
            MATH_OP_EQNO => {
                let t = s.trim();
                if !t.is_empty() {
                    self.eqno = Some(t.to_owned());
                }
            }
            MATH_OP_OP_LIMITS => {
                self.pending_limits_mode = (a & 0xFF) as u8;
            }
            MATH_OP_SYMBOL => {
                let code = (a & 0xFF) as u8;
                let fam = (b & 0xFF) as u8;
                let noad_type = ((b >> 8) & 0xFF) as u8;
                let decoded = decode_math_char(s, code, fam);
                let limits_mode = self.pending_limits_mode;
                self.pending_limits_mode = 0;
                if !decoded.text.is_empty() {
                    let is_large_op = noad_type == 17 && is_nary_operator(&decoded.text);
                    self.push_node(MathNode::Symbol {
                        text: decoded.text,
                        variant: decoded.variant,
                        is_large_op,
                        limits_mode,
                    });
                }
            }
            MATH_OP_TEXT => {
                if !s.is_empty() {
                    self.push_node(MathNode::Text(s.to_owned()));
                }
            }
            MATH_OP_TABLE_REF => {
                if a != 0 {
                    self.push_node(MathNode::TableRef(a));
                }
            }
            MATH_OP_MATH_REF => {
                if a != 0 {
                    self.push_node(MathNode::MathRef(a));
                }
            }
            MATH_OP_GROUP_START => {
                self.stack.push(BuilderFrame::Group(Vec::new()));
            }
            MATH_OP_GROUP_END => {
                if let Some(BuilderFrame::Group(nodes)) = self.stack.pop() {
                    if nodes.len() == 1 {
                        self.push_node(nodes.into_iter().next().unwrap());
                    } else if !nodes.is_empty() {
                        self.push_node(MathNode::Group(nodes));
                    }
                }
            }
            MATH_OP_SUB_START => {
                self.stack.push(BuilderFrame::Sub {
                    nodes: Vec::new(),
                    limits_mode: (a & 0xFF) as u8,
                });
            }
            MATH_OP_SUB_END => {
                if let Some(BuilderFrame::Sub {
                    nodes: sub_nodes,
                    limits_mode,
                }) = self.stack.pop()
                {
                    self.attach_script(true, sub_nodes, limits_mode);
                }
            }
            MATH_OP_SUP_START => {
                self.stack.push(BuilderFrame::Sup {
                    nodes: Vec::new(),
                    limits_mode: (a & 0xFF) as u8,
                });
            }
            MATH_OP_SUP_END => {
                if let Some(BuilderFrame::Sup {
                    nodes: sup_nodes,
                    limits_mode,
                }) = self.stack.pop()
                {
                    self.attach_script(false, sup_nodes, limits_mode);
                }
            }
            MATH_OP_FRAC_START => {
                self.stack.push(BuilderFrame::FracNum {
                    no_bar: a == 0,
                    left_delim: None,
                    right_delim: None,
                    num: Vec::new(),
                });
            }
            MATH_OP_FRAC_DELIMS => {
                let lfam = ((a >> 8) & 0xFF) as u8;
                let lcode = (a & 0xFF) as u8;
                let rfam = ((b >> 8) & 0xFF) as u8;
                let rcode = (b & 0xFF) as u8;
                let (lfont, rfont) = s.split_once('|').unwrap_or((s, ""));
                let ld = decode_delimiter(lfont, lcode, lfam);
                let rd = decode_delimiter(rfont, rcode, rfam);
                if let Some(
                    BuilderFrame::FracNum {
                        left_delim,
                        right_delim,
                        ..
                    }
                    | BuilderFrame::FracDen {
                        left_delim,
                        right_delim,
                        ..
                    },
                ) = self.stack.last_mut()
                {
                    *left_delim = ld;
                    *right_delim = rd;
                }
            }
            MATH_OP_FRAC_DEN => {
                if let Some(BuilderFrame::FracNum {
                    no_bar,
                    left_delim,
                    right_delim,
                    num,
                }) = self.stack.pop()
                {
                    self.stack.push(BuilderFrame::FracDen {
                        no_bar,
                        left_delim,
                        right_delim,
                        num,
                        den: Vec::new(),
                    });
                }
            }
            MATH_OP_FRAC_END => {
                if let Some(BuilderFrame::FracDen {
                    no_bar,
                    left_delim,
                    right_delim,
                    num,
                    den,
                }) = self.stack.pop()
                {
                    self.push_node(MathNode::Fraction {
                        num,
                        den,
                        no_bar,
                        left_delim,
                        right_delim,
                    });
                }
            }
            MATH_OP_RADICAL_START => {
                self.stack.push(BuilderFrame::Radical(Vec::new()));
            }
            MATH_OP_RADICAL_END => {
                if let Some(BuilderFrame::Radical(radicand)) = self.stack.pop() {
                    self.push_node(MathNode::Radical {
                        radicand,
                        degree: None,
                    });
                }
            }
            MATH_OP_ACCENT_START => {
                let accent_char = decode_math_accent(s, (a & 0xFF) as u8, (b & 0xFF) as u8);
                self.stack.push(BuilderFrame::Accent {
                    accent_char,
                    base: Vec::new(),
                });
            }
            MATH_OP_ACCENT_END => {
                if let Some(BuilderFrame::Accent { accent_char, base }) = self.stack.pop() {
                    self.push_node(MathNode::Accent { accent_char, base });
                }
            }
            MATH_OP_OVER_START => {
                self.stack.push(BuilderFrame::Bar {
                    is_over: true,
                    base: Vec::new(),
                });
            }
            MATH_OP_OVER_END => {
                if let Some(BuilderFrame::Bar { is_over, base }) = self.stack.pop() {
                    self.push_node(MathNode::Bar { base, is_over });
                }
            }
            MATH_OP_UNDER_START => {
                self.stack.push(BuilderFrame::Bar {
                    is_over: false,
                    base: Vec::new(),
                });
            }
            MATH_OP_UNDER_END => {
                if let Some(BuilderFrame::Bar { is_over, base }) = self.stack.pop() {
                    self.push_node(MathNode::Bar { base, is_over });
                }
            }
            MATH_OP_GROUPCHR_START => {
                self.stack.push(BuilderFrame::GroupChr {
                    is_over: a != 0,
                    base: Vec::new(),
                });
            }
            MATH_OP_GROUPCHR_END => {
                if let Some(BuilderFrame::GroupChr { is_over, base }) = self.stack.pop() {
                    self.push_node(MathNode::GroupChr { base, is_over });
                }
            }
            MATH_OP_RADICAL_JOIN => {
                self.push_node(MathNode::RadicalJoin);
            }
            MATH_OP_LEFT_DELIM => {
                let left = decode_delimiter(s, (a & 0xFF) as u8, (b & 0xFF) as u8);
                self.stack.push(BuilderFrame::Delim {
                    left,
                    body: Vec::new(),
                });
            }
            MATH_OP_RIGHT_DELIM => {
                let right = decode_delimiter(s, (a & 0xFF) as u8, (b & 0xFF) as u8);
                if matches!(self.stack.last(), Some(BuilderFrame::Delim { .. })) {
                    if let Some(BuilderFrame::Delim { left, body }) = self.stack.pop() {
                        self.push_node(MathNode::Delimiter { left, right, body });
                    }
                } else if let Some(r) = right {
                    // Never pop BuilderFrame::Root on an unmatched delimiter; emit as symbol.
                    self.push_node(MathNode::Symbol {
                        text: r,
                        variant: MathVariant::Plain,
                        is_large_op: false,
                        limits_mode: 0,
                    });
                }
            }
            MATH_OP_MATRIX_START => {
                self.stack.push(BuilderFrame::Matrix { rows: Vec::new() });
            }
            MATH_OP_MATRIX_ROW_START => {
                self.stack.push(BuilderFrame::MatrixRow { cells: Vec::new() });
            }
            MATH_OP_MATRIX_CELL_START => {
                self.stack.push(BuilderFrame::MatrixCell(Vec::new()));
            }
            MATH_OP_MATRIX_CELL_END => {
                if let Some(BuilderFrame::MatrixCell(nodes)) = self.stack.pop()
                    && let Some(BuilderFrame::MatrixRow { cells }) = self.stack.last_mut()
                {
                    cells.push(nodes);
                }
            }
            MATH_OP_MATRIX_ROW_END => {
                if let Some(BuilderFrame::MatrixRow { cells }) = self.stack.pop()
                    && let Some(BuilderFrame::Matrix { rows }) = self.stack.last_mut()
                {
                    rows.push(cells);
                }
            }
            MATH_OP_MATRIX_END => {
                if let Some(BuilderFrame::Matrix { rows }) = self.stack.pop() {
                    self.push_node(MathNode::Matrix { rows });
                }
            }
            _ => {}
        }
    }

    pub fn finish(mut self) -> CapturedMath {
        // Close any unclosed frames gracefully.
        while self.stack.len() > 1 {
            let frame = self.stack.pop().unwrap();
            match frame {
                BuilderFrame::Group(n)
                | BuilderFrame::Sub { nodes: n, .. }
                | BuilderFrame::Sup { nodes: n, .. }
                | BuilderFrame::Radical(n)
                | BuilderFrame::MatrixCell(n) => {
                    for item in n {
                        self.push_node(item);
                    }
                }
                BuilderFrame::Delim { left, body } => {
                    self.push_node(MathNode::Delimiter {
                        left,
                        right: None,
                        body,
                    });
                }
                _ => {}
            }
        }
        let nodes = match self.stack.pop() {
            Some(BuilderFrame::Root(n)) => n,
            _ => Vec::new(),
        };
        CapturedMath {
            id: self.id,
            is_display: self.is_display,
            nodes,
            eqno: self.eqno,
        }
    }

    fn current_vec_mut(&mut self) -> Option<&mut Vec<MathNode>> {
        match self.stack.last_mut()? {
            BuilderFrame::Root(v)
            | BuilderFrame::Group(v)
            | BuilderFrame::Sub { nodes: v, .. }
            | BuilderFrame::Sup { nodes: v, .. }
            | BuilderFrame::FracNum { num: v, .. }
            | BuilderFrame::FracDen { den: v, .. }
            | BuilderFrame::Radical(v)
            | BuilderFrame::Accent { base: v, .. }
            | BuilderFrame::Bar { base: v, .. }
            | BuilderFrame::GroupChr { base: v, .. }
            | BuilderFrame::Delim { body: v, .. }
            | BuilderFrame::MatrixCell(v) => Some(v),
            BuilderFrame::Matrix { .. } | BuilderFrame::MatrixRow { .. } => None,
        }
    }

    fn push_node(&mut self, node: MathNode) {
        if let Some(v) = self.current_vec_mut() {
            v.push(node);
        }
    }

    fn attach_script(&mut self, is_sub: bool, script_nodes: Vec<MathNode>, limits_mode: u8) {
        if script_nodes.is_empty() {
            return;
        }
        let Some(v) = self.current_vec_mut() else {
            return;
        };
        if let Some(last) = v.pop() {
            match last {
                MathNode::Scripts {
                    base,
                    sub,
                    sup,
                    limits_mode: prev_lim,
                } => {
                    let (new_sub, new_sup) = if is_sub {
                        (Some(script_nodes), sup)
                    } else {
                        (sub, Some(script_nodes))
                    };
                    v.push(MathNode::Scripts {
                        base,
                        sub: new_sub,
                        sup: new_sup,
                        limits_mode: if limits_mode != 0 { limits_mode } else { prev_lim },
                    });
                }
                other => {
                    let (sub, sup) = if is_sub {
                        (Some(script_nodes), None)
                    } else {
                        (None, Some(script_nodes))
                    };
                    v.push(MathNode::Scripts {
                        base: Box::new(other),
                        sub,
                        sup,
                        limits_mode,
                    });
                }
            }
        } else {
            // Standalone leading script (e.g. {}^{14}C)
            let (sub, sup) = if is_sub {
                (Some(script_nodes), None)
            } else {
                (None, Some(script_nodes))
            };
            v.push(MathNode::Scripts {
                base: Box::new(MathNode::Text(String::new())),
                sub,
                sup,
                limits_mode,
            });
        }
    }
}

fn is_nary_operator(s: &str) -> bool {
    matches!(
        s,
        "∑" | "∏"
            | "∫"
            | "∬"
            | "∭"
            | "∮"
            | "⋃"
            | "⋂"
            | "⨄"
            | "⋀"
            | "⋁"
            | "∐"
            | "⨁"
            | "⨂"
            | "⨀"
            | "⊔"
            | "⨅"
            | "⨆"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unmatched_right_delim_never_pops_root_and_middle_preserves_body() {
        let mut b = MathTreeBuilder::new(1, true);
        b.push_op(MATH_OP_LEFT_DELIM, b'[' as u32, 0, "cmr10");
        b.push_op(MATH_OP_SYMBOL, b'x' as u32, (16 << 8) | 1, "cmmi10");
        // Simulate \middle| emitted as inline symbol + stray extra right delim
        b.push_op(MATH_OP_SYMBOL, 0x6A, (19 << 8) | 2, "cmsy10");
        b.push_op(MATH_OP_SYMBOL, b'y' as u32, (16 << 8) | 1, "cmmi10");
        b.push_op(MATH_OP_RIGHT_DELIM, b']' as u32, 0, "cmr10");
        b.push_op(MATH_OP_RIGHT_DELIM, b']' as u32, 0, "cmr10");
        let m = b.finish();
        assert_eq!(m.nodes.len(), 2);
        assert!(matches!(m.nodes[0], MathNode::Delimiter { .. }));
    }
}
