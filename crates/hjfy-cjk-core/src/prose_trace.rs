//! Engine-assisted source-span prose tracing (Engine Ground-Truth IR v2) for `hjfy-pdflatex`.
//!
//! When enabled via `--hjfy-trace-prose=<path>` or `HJFY_TRACE_PROSE_OUT=<path>`,
//! records:
//! - Every project `.tex` file opened by TeX and every loaded `.cls`/`.sty` package
//!   (distinguishing `local` project-bundled files from `dist` TeX Live files).
//! - For every active `(file, line)`: direct/macro char counts, sample text, merged
//!   0-based byte column spans (`spans`), active `@currenvir` environments (`envs`),
//!   and non-prose sink hits (`sinks`: `\csname` / `scanfilename`).
//! - Aggregated runtime evidence for public macros invoked from project `.tex` files
//!   (`prose_chars`, `math_chars`, `tt_chars`, `csname_hits`, `path_hits`, `envs`, `calls`).
//!
//! Zero overhead when disabled.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

static TRACE_ENABLED: AtomicBool = AtomicBool::new(false);
static TRACER: OnceLock<Mutex<ProseTracer>> = OnceLock::new();

const MAX_SPANS_PER_LINE: usize = 32;
const MAX_SINKS_PER_LINE: usize = 32;
const MAX_MACROS_RECORDED: usize = 512;
const SPAN_MERGE_GAP: u32 = 3;

#[derive(Debug, Default, Clone)]
pub struct LineProseStats {
    pub direct_chars: u32,
    pub macro_chars: u32,
    pub sample: String,
    /// Merged inclusive-exclusive 0-based byte column spans `[start, end]` where visible
    /// non-math characters were emitted.
    pub spans: Vec<(u32, u32)>,
    /// Active LaTeX `@currenvir` names observed on this line.
    pub envs: BTreeSet<String>,
    /// Merged non-prose sink hits `(col_start, col_end, kind_code)` where
    /// `kind_code` is `'c'` (`\csname`) or `'p'` (`scanfilename` path).
    pub sinks: Vec<(u32, u32, char)>,
}

impl LineProseStats {
    fn add_span(&mut self, col: u32) {
        let end = col.saturating_add(1);
        merge_col_interval(&mut self.spans, col, end, MAX_SPANS_PER_LINE);
    }

    fn add_sink(&mut self, col: u32, kind: char) {
        let end = col.saturating_add(1);
        for item in &mut self.sinks {
            if item.2 == kind
                && col <= item.1.saturating_add(SPAN_MERGE_GAP)
                && end.saturating_add(SPAN_MERGE_GAP) >= item.0
            {
                item.0 = item.0.min(col);
                item.1 = item.1.max(end);
                return;
            }
        }
        if self.sinks.len() < MAX_SINKS_PER_LINE {
            self.sinks.push((col, end, kind));
        } else if let Some(last) = self.sinks.iter_mut().rev().find(|s| s.2 == kind) {
            last.0 = last.0.min(col);
            last.1 = last.1.max(end);
        }
    }
}

fn merge_col_interval(spans: &mut Vec<(u32, u32)>, start: u32, end: u32, max_len: usize) {
    if let Some(last) = spans.last_mut()
        && start <= last.1.saturating_add(SPAN_MERGE_GAP)
        && end.saturating_add(SPAN_MERGE_GAP) >= last.0
    {
        last.0 = last.0.min(start);
        last.1 = last.1.max(end);
        return;
    }
    for span in spans.iter_mut() {
        if start <= span.1.saturating_add(SPAN_MERGE_GAP)
            && end.saturating_add(SPAN_MERGE_GAP) >= span.0
        {
            span.0 = span.0.min(start);
            span.1 = span.1.max(end);
            return;
        }
    }
    if spans.len() < max_len {
        spans.push((start, end));
    } else if !spans.is_empty() {
        let min_s = spans.iter().map(|s| s.0).min().unwrap_or(start).min(start);
        let max_e = spans.iter().map(|s| s.1).max().unwrap_or(end).max(end);
        spans[0] = (min_s, max_e);
        spans.truncate(1);
    }
}

#[derive(Debug, Default, Clone)]
pub struct FileProseTrace {
    pub lines: BTreeMap<u32, LineProseStats>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedPackage {
    pub ext: String,
    pub origin: &'static str,
    pub path: Option<String>,
}

#[derive(Debug, Default, Clone)]
pub struct MacroEvidence {
    pub prose_chars: u32,
    pub math_chars: u32,
    pub tt_chars: u32,
    pub csname_hits: u32,
    pub path_hits: u32,
    pub envs: BTreeSet<String>,
    pub call_sites: BTreeSet<(String, u32)>,
}

#[derive(Debug)]
struct ProseTracer {
    output_path: PathBuf,
    files: BTreeMap<String, FileProseTrace>,
    packages: BTreeMap<String, LoadedPackage>,
    envs_seen: BTreeSet<String>,
    macros: BTreeMap<String, MacroEvidence>,
    flushed: bool,
}

impl ProseTracer {
    fn new(output_path: PathBuf) -> Self {
        Self {
            output_path,
            files: BTreeMap::new(),
            packages: BTreeMap::new(),
            envs_seen: BTreeSet::new(),
            macros: BTreeMap::new(),
            flushed: false,
        }
    }

    fn record_file_open(&mut self, raw_path: &str) {
        if let Some(norm) = normalize_project_tex_path(raw_path) {
            self.files.entry(norm).or_default();
            return;
        }
        if let Some((pkg_name, pkg_info)) = classify_loaded_package(raw_path) {
            self.packages
                .entry(pkg_name)
                .and_modify(|existing| {
                    if pkg_info.origin == "local" && existing.origin != "local" {
                        *existing = pkg_info.clone();
                    }
                })
                .or_insert(pkg_info);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn record_char_v2(
        &mut self,
        raw_path: &str,
        line_no: u32,
        byte_col: u32,
        cp: u32,
        is_macro: bool,
        is_math: bool,
        is_tt: bool,
        env_name: &str,
        macro_chain: &str,
    ) {
        let Some(norm) = normalize_project_tex_path(raw_path) else {
            return;
        };
        let file_entry = self.files.entry(norm.clone()).or_default();
        if line_no == 0 {
            return;
        }
        let clean_env = env_name.trim();
        if !clean_env.is_empty() && clean_env.len() <= 64 {
            self.envs_seen.insert(clean_env.to_owned());
        }

        let line_entry = file_entry.lines.entry(line_no).or_default();
        if is_macro {
            line_entry.macro_chars = line_entry.macro_chars.saturating_add(1);
        } else {
            line_entry.direct_chars = line_entry.direct_chars.saturating_add(1);
        }
        line_entry.add_span(byte_col);
        if !clean_env.is_empty() && clean_env.len() <= 64 && line_entry.envs.len() < 8 {
            line_entry.envs.insert(clean_env.to_owned());
        }
        if line_entry.sample.chars().count() < 40
            && let Some(ch) = char::from_u32(cp)
            && !ch.is_control()
        {
            line_entry.sample.push(ch);
        }

        if !macro_chain.is_empty() {
            let mut seen: [&str; 8] = [""; 8];
            let mut seen_len = 0usize;
            for mname in macro_chain.split('|') {
                if !is_trackable_public_macro(mname) || seen[..seen_len].contains(&mname) {
                    continue;
                }
                if seen_len < seen.len() {
                    seen[seen_len] = mname;
                    seen_len += 1;
                }
                if !self.macros.contains_key(mname) && self.macros.len() >= MAX_MACROS_RECORDED {
                    continue;
                }
                let ev = self.macros.entry(mname.to_owned()).or_default();
                if is_math {
                    ev.math_chars = ev.math_chars.saturating_add(1);
                } else {
                    ev.prose_chars = ev.prose_chars.saturating_add(1);
                    if is_tt {
                        ev.tt_chars = ev.tt_chars.saturating_add(1);
                    }
                }
                if !clean_env.is_empty() && ev.envs.len() < 8 {
                    ev.envs.insert(clean_env.to_owned());
                }
                if ev.call_sites.len() < 32 {
                    ev.call_sites.insert((norm.clone(), line_no));
                }
            }
        }
    }

    fn record_sink(
        &mut self,
        raw_path: &str,
        line_no: u32,
        byte_col: u32,
        sink_kind: u8,
        macro_chain: &str,
    ) {
        let Some(norm) = normalize_project_tex_path(raw_path) else {
            return;
        };
        if line_no == 0 {
            return;
        }
        let kind_ch = match sink_kind {
            1 => 'c',
            2 => 'p',
            _ => return,
        };
        let file_entry = self.files.entry(norm.clone()).or_default();
        let line_entry = file_entry.lines.entry(line_no).or_default();
        line_entry.add_sink(byte_col, kind_ch);

        if !macro_chain.is_empty() {
            let mut seen: [&str; 8] = [""; 8];
            let mut seen_len = 0usize;
            for mname in macro_chain.split('|') {
                if !is_trackable_public_macro(mname) || seen[..seen_len].contains(&mname) {
                    continue;
                }
                if seen_len < seen.len() {
                    seen[seen_len] = mname;
                    seen_len += 1;
                }
                if !self.macros.contains_key(mname) && self.macros.len() >= MAX_MACROS_RECORDED {
                    continue;
                }
                let ev = self.macros.entry(mname.to_owned()).or_default();
                if sink_kind == 1 {
                    ev.csname_hits = ev.csname_hits.saturating_add(1);
                } else {
                    ev.path_hits = ev.path_hits.saturating_add(1);
                }
                if ev.call_sites.len() < 32 {
                    ev.call_sites.insert((norm.clone(), line_no));
                }
            }
        }
    }

    fn to_json(&self) -> String {
        let mut out = String::with_capacity(8192);
        out.push_str("{\"schema_version\":2,\"files\":{");
        for (fi, (path, ftrace)) in self.files.iter().enumerate() {
            if fi > 0 {
                out.push(',');
            }
            push_json_str(&mut out, path);
            out.push_str(":{\"lines\":{");
            for (li, (line_no, stats)) in ftrace.lines.iter().enumerate() {
                if li > 0 {
                    out.push(',');
                }
                out.push('"');
                out.push_str(&line_no.to_string());
                out.push_str("\":{\"d\":");
                out.push_str(&stats.direct_chars.to_string());
                out.push_str(",\"m\":");
                out.push_str(&stats.macro_chars.to_string());
                out.push_str(",\"s\":");
                push_json_str(&mut out, &stats.sample);
                if !stats.spans.is_empty() {
                    out.push_str(",\"spans\":[");
                    for (si, (a, b)) in stats.spans.iter().enumerate() {
                        if si > 0 {
                            out.push(',');
                        }
                        out.push('[');
                        out.push_str(&a.to_string());
                        out.push(',');
                        out.push_str(&b.to_string());
                        out.push(']');
                    }
                    out.push(']');
                }
                if !stats.envs.is_empty() {
                    out.push_str(",\"envs\":[");
                    for (ei, env) in stats.envs.iter().enumerate() {
                        if ei > 0 {
                            out.push(',');
                        }
                        push_json_str(&mut out, env);
                    }
                    out.push(']');
                }
                if !stats.sinks.is_empty() {
                    out.push_str(",\"sinks\":[");
                    for (ki, (a, b, ch)) in stats.sinks.iter().enumerate() {
                        if ki > 0 {
                            out.push(',');
                        }
                        out.push('[');
                        out.push_str(&a.to_string());
                        out.push(',');
                        out.push_str(&b.to_string());
                        out.push_str(",\"");
                        out.push(*ch);
                        out.push_str("\"]");
                    }
                    out.push(']');
                }
                out.push('}');
            }
            out.push_str("}}");
        }
        out.push_str("},\"packages\":{");
        for (pi, (name, info)) in self.packages.iter().enumerate() {
            if pi > 0 {
                out.push(',');
            }
            push_json_str(&mut out, name);
            out.push_str(":{\"ext\":");
            push_json_str(&mut out, &info.ext);
            out.push_str(",\"origin\":");
            push_json_str(&mut out, info.origin);
            if let Some(ref p) = info.path {
                out.push_str(",\"path\":");
                push_json_str(&mut out, p);
            }
            out.push('}');
        }
        out.push_str("},\"envs_seen\":[");
        for (ei, env) in self.envs_seen.iter().enumerate() {
            if ei > 0 {
                out.push(',');
            }
            push_json_str(&mut out, env);
        }
        out.push_str("],\"macros\":{");
        for (mi, (name, ev)) in self.macros.iter().enumerate() {
            if mi > 0 {
                out.push(',');
            }
            push_json_str(&mut out, name);
            out.push_str(":{\"prose_chars\":");
            out.push_str(&ev.prose_chars.to_string());
            out.push_str(",\"math_chars\":");
            out.push_str(&ev.math_chars.to_string());
            out.push_str(",\"tt_chars\":");
            out.push_str(&ev.tt_chars.to_string());
            out.push_str(",\"csname_hits\":");
            out.push_str(&ev.csname_hits.to_string());
            out.push_str(",\"path_hits\":");
            out.push_str(&ev.path_hits.to_string());
            out.push_str(",\"calls\":");
            out.push_str(&ev.call_sites.len().to_string());
            if !ev.envs.is_empty() {
                out.push_str(",\"envs\":[");
                for (ei, env) in ev.envs.iter().enumerate() {
                    if ei > 0 {
                        out.push(',');
                    }
                    push_json_str(&mut out, env);
                }
                out.push(']');
            }
            out.push('}');
        }
        out.push_str("}}\n");
        out
    }

    fn flush(&mut self) {
        if self.flushed {
            return;
        }
        self.flushed = true;
        if let Some(parent) = self.output_path.parent()
            && !parent.as_os_str().is_empty()
        {
            let _ = fs::create_dir_all(parent);
        }
        let json = self.to_json();
        let _ = fs::write(&self.output_path, json.as_bytes());
    }
}

/// Enables prose tracing and writes the JSON trace to `output_path` on exit.
pub fn enable_prose_trace(output_path: PathBuf) {
    if let Some(mutex) = TRACER.get() {
        if let Ok(mut guard) = mutex.lock() {
            guard.output_path = output_path;
            guard.files.clear();
            guard.packages.clear();
            guard.envs_seen.clear();
            guard.macros.clear();
            guard.flushed = false;
        }
    } else {
        let _ = TRACER.set(Mutex::new(ProseTracer::new(output_path)));
    }
    TRACE_ENABLED.store(true, Ordering::Relaxed);
}

#[inline]
pub fn is_prose_trace_enabled() -> bool {
    TRACE_ENABLED.load(Ordering::Relaxed)
}

pub fn record_file_open(raw_path: &str) {
    if !is_prose_trace_enabled() {
        return;
    }
    if let Some(mutex) = TRACER.get()
        && let Ok(mut guard) = mutex.lock()
    {
        guard.record_file_open(raw_path);
    }
}

pub fn record_prose_char(raw_path: &str, line_no: u32, cp: u32, is_macro: bool) {
    record_prose_char_v2(raw_path, line_no, 0, cp, is_macro, false, false, "", "");
}

#[allow(clippy::too_many_arguments)]
pub fn record_prose_char_v2(
    raw_path: &str,
    line_no: u32,
    byte_col: u32,
    cp: u32,
    is_macro: bool,
    is_math: bool,
    is_tt: bool,
    env_name: &str,
    macro_chain: &str,
) {
    if !is_prose_trace_enabled() {
        return;
    }
    if let Some(mutex) = TRACER.get()
        && let Ok(mut guard) = mutex.lock()
    {
        guard.record_char_v2(
            raw_path,
            line_no,
            byte_col,
            cp,
            is_macro,
            is_math,
            is_tt,
            env_name,
            macro_chain,
        );
    }
}

pub fn record_sink(
    raw_path: &str,
    line_no: u32,
    byte_col: u32,
    sink_kind: u8,
    macro_chain: &str,
) {
    if !is_prose_trace_enabled() {
        return;
    }
    if let Some(mutex) = TRACER.get()
        && let Ok(mut guard) = mutex.lock()
    {
        guard.record_sink(raw_path, line_no, byte_col, sink_kind, macro_chain);
    }
}

pub fn flush_prose_trace() {
    if !is_prose_trace_enabled() {
        return;
    }
    if let Some(mutex) = TRACER.get()
        && let Ok(mut guard) = mutex.lock()
    {
        guard.flush();
    }
}

/// Normalizes a TeX source file path to a project-relative `.tex` path.
/// Returns `None` for TeX Live system files, style/class/aux files, or empty paths.
pub fn normalize_project_tex_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty() {
        return None;
    }
    let slash = trimmed.replace('\\', "/");
    if is_system_tex_path(&slash) {
        return None;
    }
    let mut rel = slash.as_str();
    while let Some(rest) = rel.strip_prefix("./") {
        rel = rest;
    }
    if rel.is_empty() || rel.starts_with("../") {
        return None;
    }
    let lower = rel.to_ascii_lowercase();
    if lower.ends_with(".tex") {
        Some(rel.to_owned())
    } else {
        None
    }
}

fn is_system_tex_path(slash: &str) -> bool {
    slash.starts_with('/')
        || slash.contains("/texmf-dist/")
        || slash.contains("/texmf-var/")
        || slash.contains("/texlive/")
}

/// Classifies any `.sty` or `.cls` file opened by TeX into `(package_name, LoadedPackage)`.
pub fn classify_loaded_package(raw: &str) -> Option<(String, LoadedPackage)> {
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty() {
        return None;
    }
    let slash = trimmed.replace('\\', "/");
    let filename = slash.rsplit('/').next()?;
    let (stem, ext) = filename.rsplit_once('.')?;
    let ext_lower = ext.to_ascii_lowercase();
    if ext_lower != "sty" && ext_lower != "cls" {
        return None;
    }
    if stem.is_empty() {
        return None;
    }
    if is_system_tex_path(&slash) {
        return Some((
            stem.to_owned(),
            LoadedPackage {
                ext: ext_lower,
                origin: "dist",
                path: None,
            },
        ));
    }
    let mut rel = slash.as_str();
    while let Some(rest) = rel.strip_prefix("./") {
        rel = rest;
    }
    if rel.is_empty() || rel.starts_with("../") {
        return None;
    }
    Some((
        stem.to_owned(),
        LoadedPackage {
            ext: ext_lower,
            origin: "local",
            path: Some(rel.to_owned()),
        },
    ))
}

fn is_trackable_public_macro(name: &str) -> bool {
    if name.is_empty() || name.len() > 48 {
        return false;
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_alphabetic() || b == b'*')
    {
        return false;
    }
    // Skip ubiquitous LaTeX kernel / formatting primitives so the macro evidence table
    // stays compact and focused on user/template macros.
    !matches!(
        name,
        "begin"
            | "end"
            | "document"
            | "enddocument"
            | "par"
            | "protect"
            | "relax"
            | "selectfont"
            | "normalfont"
            | "rmfamily"
            | "sffamily"
            | "ttfamily"
            | "bfseries"
            | "mdseries"
            | "itshape"
            | "upshape"
            | "scshape"
            | "slshape"
            | "emph"
            | "textbf"
            | "textit"
            | "textsf"
            | "texttt"
            | "textrm"
            | "textsc"
            | "textnormal"
            | "text"
            | "mbox"
            | "hbox"
            | "vbox"
            | "makebox"
            | "parbox"
            | "textcolor"
            | "color"
            | "footnote"
            | "caption"
            | "section"
            | "subsection"
            | "subsubsection"
            | "paragraph"
            | "subparagraph"
            | "chapter"
            | "title"
            | "author"
            | "maketitle"
            | "item"
            | "ref"
            | "eqref"
            | "pageref"
            | "cite"
            | "citep"
            | "citet"
            | "label"
            | "href"
            | "url"
            | "usepackage"
            | "RequirePackage"
            | "documentclass"
            | "input"
            | "include"
            | "setlength"
            | "setcounter"
            | "stepcounter"
            | "refstepcounter"
            | "hspace"
            | "vspace"
            | "noindent"
            | "centering"
            | "raggedright"
            | "raggedleft"
            | "small"
            | "footnotesize"
            | "scriptsize"
            | "tiny"
            | "large"
            | "Large"
            | "LARGE"
            | "huge"
            | "Huge"
            | "normalsize"
            | "ensuremath"
            | "mathnormal"
            | "mathrm"
            | "mathbf"
            | "mathit"
            | "mathsf"
            | "mathtt"
            | "mathcal"
            | "mathbb"
            | "bm"
            | "boldsymbol"
    )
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
    fn normalizes_project_tex_paths_and_classifies_packages() {
        assert_eq!(
            normalize_project_tex_path("./sections/intro.tex").as_deref(),
            Some("sections/intro.tex")
        );
        assert_eq!(
            normalize_project_tex_path("main.tex").as_deref(),
            Some("main.tex")
        );
        assert_eq!(
            normalize_project_tex_path(
                "/usr/local/texlive/2026/texmf-dist/tex/latex/base/article.cls"
            ),
            None
        );
        assert_eq!(normalize_project_tex_path("./main.aux"), None);
        assert_eq!(normalize_project_tex_path("./custom.sty"), None);

        assert_eq!(
            classify_loaded_package(
                "/usr/local/texlive/2026/texmf-dist/tex/latex/base/article.cls"
            ),
            Some((
                "article".into(),
                LoadedPackage {
                    ext: "cls".into(),
                    origin: "dist",
                    path: None,
                }
            ))
        );
        assert_eq!(
            classify_loaded_package("./styles/mycustom.sty"),
            Some((
                "mycustom".into(),
                LoadedPackage {
                    ext: "sty".into(),
                    origin: "local",
                    path: Some("styles/mycustom.sty".into()),
                }
            ))
        );
    }

    #[test]
    fn serializes_compact_v2_trace_json_with_spans_packages_macros_and_sinks() {
        let mut tracer = ProseTracer::new(PathBuf::from("/tmp/unused.json"));
        tracer.record_file_open("./main.tex");
        tracer.record_file_open("./macros.tex");
        tracer.record_file_open("./styles/localpkg.sty");
        tracer.record_file_open("/usr/local/texlive/2026/texmf-dist/tex/latex/amsmath/amsmath.sty");
        tracer.record_char_v2(
            "./main.tex",
            12,
            0,
            'H' as u32,
            false,
            false,
            false,
            "abstract",
            "",
        );
        tracer.record_char_v2(
            "./main.tex",
            12,
            1,
            'i' as u32,
            false,
            false,
            false,
            "abstract",
            "",
        );
        tracer.record_char_v2(
            "./main.tex",
            15,
            10,
            'A' as u32,
            true,
            false,
            false,
            "document",
            "mybadge|textbf",
        );
        tracer.record_sink("./main.tex", 18, 14, 1, "mykey");
        let json = tracer.to_json();
        assert!(json.contains("\"schema_version\":2"), "json:\n{json}");
        assert!(json.contains("\"macros.tex\":{\"lines\":{}}"), "json:\n{json}");
        assert!(json.contains("\"spans\":[[0,2]]"), "json:\n{json}");
        assert!(json.contains("\"envs\":[\"abstract\"]"), "json:\n{json}");
        assert!(json.contains("\"sinks\":[[14,15,\"c\"]]"), "json:\n{json}");
        assert!(
            json.contains("\"localpkg\":{\"ext\":\"sty\",\"origin\":\"local\",\"path\":\"styles/localpkg.sty\"}"),
            "json:\n{json}"
        );
        assert!(
            json.contains("\"amsmath\":{\"ext\":\"sty\",\"origin\":\"dist\"}"),
            "json:\n{json}"
        );
        assert!(
            json.contains("\"mybadge\":{\"prose_chars\":1,\"math_chars\":0"),
            "json:\n{json}"
        );
        assert!(
            json.contains("\"mykey\":{\"prose_chars\":0,\"math_chars\":0,\"tt_chars\":0,\"csname_hits\":1"),
            "json:\n{json}"
        );
    }
}
