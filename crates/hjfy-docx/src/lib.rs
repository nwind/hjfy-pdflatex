//! Structured DOCX (OOXML + native OMML math + tables + pure-Rust `hayro` PDF
//! figure rendering) engine for `hjfy-pdflatex`.

pub mod collector;
pub mod ir;
pub mod math_font_map;
pub mod math_noad;
pub mod media;
pub mod omml;
pub mod ooxml;
pub mod styles;
pub mod tex_encoding;

pub use collector::{DocxConfig, enable_docx, finalize_docx, is_docx_enabled};
pub use ooxml::DocxError;
