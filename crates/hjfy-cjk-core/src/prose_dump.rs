//! Streaming plain-text prose dumper (`--hjfy-dump-prose=<path>`) for `hjfy-pdflatex`.
//!
//! When enabled via `--hjfy-dump-prose=<path>` or `HJFY_DUMP_PROSE_OUT=<path>`,
//! streams cleaned natural-language prose segments as JSONL while TeX typesets
//! horizontal-mode text. Automatically:
//! - Preserves word spaces, paragraph/table-cell boundaries, and `<MATH>` placeholders
//!   so downstream tokenizers and N-gram extractors never glue words across formulas;
//! - Expands user macros (e.g. `\newcommand{\ours}{FlashAttention}`) via the real TeX engine;
//! - Skips TeX Live system files, `.sty`/`.cls`/`.bbl`, `\iffalse` dead branches,
//!   monospaced/code fonts (`is_tt`), and non-prose environments (`verbatim`, `lstlisting`,
//!   `thebibliography`, `tikzpicture`, etc.);
//! - Deduplicates adjacent measurement-box replays (e.g. `tabularx` / `amsmath`).
//!
//! Zero overhead when disabled.

use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::prose_trace::normalize_project_tex_path;

static DUMP_ENABLED: AtomicBool = AtomicBool::new(false);
static DUMPER: OnceLock<Mutex<ProseDumper>> = OnceLock::new();

pub const BOUNDARY_SPACE: u8 = 1;
pub const BOUNDARY_MATH: u8 = 2;
pub const BOUNDARY_PAR: u8 = 3;

const RECENT_DEDUP_WINDOW: usize = 8;
const MAX_SEGMENT_BYTES: usize = 16 * 1024;

struct ProseDumper {
    output_path: PathBuf,
    writer: Option<BufWriter<File>>,
    cur_file: String,
    cur_env: String,
    cur_line: u32,
    cur_buf: String,
    recent: VecDeque<(String, String, String)>,
    flushed: bool,
}

impl ProseDumper {
    fn new(output_path: PathBuf) -> Self {
        Self {
            output_path,
            writer: None,
            cur_file: String::new(),
            cur_env: String::new(),
            cur_line: 0,
            cur_buf: String::new(),
            recent: VecDeque::with_capacity(RECENT_DEDUP_WINDOW),
            flushed: false,
        }
    }

    fn reset(&mut self, output_path: PathBuf) {
        self.flush_all();
        self.output_path = output_path;
        self.writer = None;
        self.cur_file.clear();
        self.cur_env.clear();
        self.cur_line = 0;
        self.cur_buf.clear();
        self.recent.clear();
        self.flushed = false;
    }

    fn ensure_writer(&mut self) -> Option<&mut BufWriter<File>> {
        if self.writer.is_none() {
            if let Some(parent) = self.output_path.parent()
                && !parent.as_os_str().is_empty()
            {
                let _ = fs::create_dir_all(parent);
            }
            if let Ok(file) = File::create(&self.output_path) {
                self.writer = Some(BufWriter::with_capacity(64 * 1024, file));
            }
        }
        self.writer.as_mut()
    }

    fn record_char(
        &mut self,
        raw_path: &str,
        line_no: u32,
        cp: u32,
        is_math: bool,
        is_tt: bool,
        env_name: &str,
    ) {
        if is_math {
            return;
        }
        let Some(norm_file) = normalize_project_tex_path(raw_path) else {
            return;
        };
        let clean_env = env_name.trim();
        if is_non_prose_env(clean_env) {
            return;
        }
        if is_tt {
            // Treat monospaced code spans as word separators rather than gluing neighbors.
            self.push_space();
            return;
        }
        let Some(ch) = decode_tex_char(cp) else {
            return;
        };

        if !self.cur_buf.is_empty()
            && (self.cur_file != norm_file
                || self.cur_env != clean_env
                || self.cur_buf.len() >= MAX_SEGMENT_BYTES)
        {
            self.flush_segment();
        }

        if self.cur_buf.is_empty() {
            self.cur_file.clear();
            self.cur_file.push_str(&norm_file);
            self.cur_env.clear();
            self.cur_env.push_str(clean_env);
            self.cur_line = line_no;
        }

        self.cur_buf.push(ch);
    }

    fn record_boundary(&mut self, kind: u8) {
        match kind {
            BOUNDARY_SPACE => self.push_space(),
            BOUNDARY_MATH => self.push_math_marker(),
            BOUNDARY_PAR => self.flush_segment(),
            _ => {}
        }
    }

    fn push_space(&mut self) {
        if !self.cur_buf.is_empty() && !self.cur_buf.ends_with(' ') {
            self.cur_buf.push(' ');
        }
    }

    fn push_math_marker(&mut self) {
        if self.cur_buf.is_empty() {
            return;
        }
        let trimmed = self.cur_buf.trim_end();
        if trimmed.ends_with("<MATH>") {
            if !self.cur_buf.ends_with(' ') {
                self.cur_buf.push(' ');
            }
            return;
        }
        if !self.cur_buf.ends_with(' ') {
            self.cur_buf.push(' ');
        }
        self.cur_buf.push_str("<MATH> ");
    }

    fn flush_segment(&mut self) {
        let normalized = normalize_segment_text(&self.cur_buf);
        self.cur_buf.clear();
        if normalized.is_empty() || normalized == "<MATH>" {
            return;
        }

        let key = (
            self.cur_file.clone(),
            self.cur_env.clone(),
            normalized.clone(),
        );
        if self.recent.contains(&key) {
            return;
        }
        if self.recent.len() >= RECENT_DEDUP_WINDOW {
            self.recent.pop_front();
        }
        self.recent.push_back(key);

        let mut line = String::with_capacity(normalized.len() + 96);
        line.push_str("{\"file\":");
        push_json_str(&mut line, &self.cur_file);
        line.push_str(",\"line\":");
        line.push_str(&self.cur_line.to_string());
        line.push_str(",\"env\":");
        push_json_str(&mut line, &self.cur_env);
        line.push_str(",\"text\":");
        push_json_str(&mut line, &normalized);
        line.push_str("}\n");

        if let Some(w) = self.ensure_writer() {
            let _ = w.write_all(line.as_bytes());
        }
    }

    fn flush_all(&mut self) {
        if self.flushed {
            return;
        }
        self.flushed = true;
        self.flush_segment();
        // Ensure output file exists even if document produced zero prose segments.
        if let Some(w) = self.ensure_writer() {
            let _ = w.flush();
        }
    }
}

/// Enables streaming JSONL prose dumping to `output_path`.
pub fn enable_prose_dump(output_path: PathBuf) {
    if let Some(mutex) = DUMPER.get() {
        if let Ok(mut guard) = mutex.lock() {
            guard.reset(output_path);
        }
    } else {
        let _ = DUMPER.set(Mutex::new(ProseDumper::new(output_path)));
    }
    DUMP_ENABLED.store(true, Ordering::Relaxed);
}

#[inline]
pub fn is_prose_dump_enabled() -> bool {
    DUMP_ENABLED.load(Ordering::Relaxed)
}

pub fn record_dump_char(
    raw_path: &str,
    line_no: u32,
    cp: u32,
    is_math: bool,
    is_tt: bool,
    env_name: &str,
) {
    if !is_prose_dump_enabled() {
        return;
    }
    if let Some(mutex) = DUMPER.get()
        && let Ok(mut guard) = mutex.lock()
    {
        guard.record_char(raw_path, line_no, cp, is_math, is_tt, env_name);
    }
}

pub fn record_dump_boundary(kind: u8) {
    if !is_prose_dump_enabled() {
        return;
    }
    if let Some(mutex) = DUMPER.get()
        && let Ok(mut guard) = mutex.lock()
    {
        guard.record_boundary(kind);
    }
}

pub fn flush_prose_dump() {
    if !is_prose_dump_enabled() {
        return;
    }
    if let Some(mutex) = DUMPER.get()
        && let Ok(mut guard) = mutex.lock()
    {
        guard.flush_all();
    }
}

fn is_non_prose_env(env: &str) -> bool {
    matches!(
        env,
        "verbatim"
            | "verbatim*"
            | "Verbatim"
            | "BVerbatim"
            | "LVerbatim"
            | "alltt"
            | "lstlisting"
            | "minted"
            | "code"
            | "thebibliography"
            | "tikzpicture"
            | "pgfpicture"
            | "filecontents"
            | "filecontents*"
            | "comment"
    )
}

fn decode_tex_char(cp: u32) -> Option<char> {
    if (0x20..=0x7E).contains(&cp) {
        return char::from_u32(cp);
    }
    if (0xC0..=0xFF).contains(&cp) {
        // Common Latin-1 / T1 accented letters.
        return char::from_u32(cp);
    }
    if cp >= 0x100 {
        let ch = char::from_u32(cp)?;
        if !ch.is_control() {
            return Some(ch);
        }
    }
    None
}

fn normalize_segment_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = true;
    for tok in raw.split_whitespace() {
        if tok == "<MATH>" && out.ends_with("<MATH>") {
            continue;
        }
        if !prev_space {
            out.push(' ');
        }
        out.push_str(tok);
        prev_space = false;
    }
    // Strip leading/trailing isolated <MATH> markers.
    let trimmed = out
        .trim()
        .trim_start_matches("<MATH>")
        .trim_end_matches("<MATH>")
        .trim();
    trimmed.to_owned()
}

fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dumps_segments_with_spaces_math_markers_and_filters() {
        let path = std::env::temp_dir().join("hjfy_unit_prose_dump.jsonl");
        let _ = fs::remove_file(&path);

        let mut d = ProseDumper::new(path.clone());
        for ch in "Hello".chars() {
            d.record_char("./main.tex", 5, ch as u32, false, false, "document");
        }
        d.record_boundary(BOUNDARY_SPACE);
        for ch in "world".chars() {
            d.record_char("./main.tex", 5, ch as u32, false, false, "document");
        }
        d.record_boundary(BOUNDARY_MATH);
        d.record_boundary(BOUNDARY_MATH); // duplicate collapses
        for ch in "value".chars() {
            d.record_char("./main.tex", 5, ch as u32, false, false, "document");
        }
        d.record_boundary(BOUNDARY_PAR);

        // Non-prose environment should be dropped
        for ch in "ignored_code".chars() {
            d.record_char("./main.tex", 10, ch as u32, false, false, "lstlisting");
        }
        d.record_boundary(BOUNDARY_PAR);

        // tt font should act as space separator, not emit code identifier
        for ch in "Use".chars() {
            d.record_char("./main.tex", 12, ch as u32, false, false, "document");
        }
        for ch in "my_func()".chars() {
            d.record_char("./main.tex", 12, ch as u32, false, true, "document");
        }
        for ch in "here.".chars() {
            d.record_char("./main.tex", 12, ch as u32, false, false, "document");
        }
        d.record_boundary(BOUNDARY_PAR);

        // Duplicate replay (e.g. tabularx measure pass) should be deduplicated
        for ch in "Use".chars() {
            d.record_char("./main.tex", 12, ch as u32, false, false, "document");
        }
        d.record_boundary(BOUNDARY_SPACE);
        for ch in "here.".chars() {
            d.record_char("./main.tex", 12, ch as u32, false, false, "document");
        }
        d.record_boundary(BOUNDARY_PAR);

        d.flush_all();

        let content = fs::read_to_string(&path).expect("jsonl written");
        let lines: Vec<&str> = content.lines().collect();
        assert_eq!(lines.len(), 2, "content:\n{content}");
        assert!(lines[0].contains("\"text\":\"Hello world <MATH> value\""));
        assert!(lines[1].contains("\"text\":\"Use here.\""));

        let _ = fs::remove_file(&path);
    }
}
