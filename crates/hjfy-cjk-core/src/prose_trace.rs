//! Engine-assisted source-span prose tracing for `hjfy-pdflatex`.
//!
//! When enabled via `--hjfy-trace-prose=<path>` or `HJFY_TRACE_PROSE_OUT=<path>`,
//! records every project `.tex` file opened by TeX and every `(file, line)` that
//! actually emits visible horizontal-mode characters (distinguishing direct file
//! characters from macro-expanded characters). Zero overhead when disabled.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

static TRACE_ENABLED: AtomicBool = AtomicBool::new(false);
static TRACER: OnceLock<Mutex<ProseTracer>> = OnceLock::new();

#[derive(Debug, Default, Clone)]
pub struct LineProseStats {
    pub direct_chars: u32,
    pub macro_chars: u32,
    pub sample: String,
}

#[derive(Debug, Default, Clone)]
pub struct FileProseTrace {
    pub lines: BTreeMap<u32, LineProseStats>,
}

#[derive(Debug)]
struct ProseTracer {
    output_path: PathBuf,
    files: BTreeMap<String, FileProseTrace>,
    flushed: bool,
}

impl ProseTracer {
    fn new(output_path: PathBuf) -> Self {
        Self {
            output_path,
            files: BTreeMap::new(),
            flushed: false,
        }
    }

    fn record_file_open(&mut self, raw_path: &str) {
        if let Some(norm) = normalize_project_tex_path(raw_path) {
            self.files.entry(norm).or_default();
        }
    }

    fn record_char(&mut self, raw_path: &str, line_no: u32, cp: u32, is_macro: bool) {
        let Some(norm) = normalize_project_tex_path(raw_path) else {
            return;
        };
        let file_entry = self.files.entry(norm).or_default();
        if line_no == 0 {
            return;
        }
        let line_entry = file_entry.lines.entry(line_no).or_default();
        if is_macro {
            line_entry.macro_chars = line_entry.macro_chars.saturating_add(1);
        } else {
            line_entry.direct_chars = line_entry.direct_chars.saturating_add(1);
        }
        if line_entry.sample.chars().count() < 40
            && let Some(ch) = char::from_u32(cp)
            && !ch.is_control()
        {
            line_entry.sample.push(ch);
        }
    }

    fn to_json(&self) -> String {
        let mut out = String::with_capacity(4096);
        out.push_str("{\"schema_version\":1,\"files\":{");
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
                out.push('}');
            }
            out.push_str("}}");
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
    if !is_prose_trace_enabled() {
        return;
    }
    if let Some(mutex) = TRACER.get()
        && let Ok(mut guard) = mutex.lock()
    {
        guard.record_char(raw_path, line_no, cp, is_macro);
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
    // Skip absolute system paths (TeX Live texmf-dist, /usr, /opt, etc.).
    if slash.starts_with('/')
        || slash.contains("/texmf-dist/")
        || slash.contains("/texmf-var/")
        || slash.contains("/texlive/")
    {
        return None;
    }
    let mut rel = slash.as_str();
    while let Some(rest) = rel.strip_prefix("./") {
        rel = rest;
    }
    if rel.is_empty() || rel.starts_with("../") {
        return None;
    }
    // Keep only .tex (or extensionless TeX inputs that TeX resolved as .tex).
    let lower = rel.to_ascii_lowercase();
    if lower.ends_with(".tex") {
        Some(rel.to_owned())
    } else {
        None
    }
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
    fn normalizes_project_tex_paths_and_filters_system_files() {
        assert_eq!(
            normalize_project_tex_path("./sections/intro.tex").as_deref(),
            Some("sections/intro.tex")
        );
        assert_eq!(
            normalize_project_tex_path("main.tex").as_deref(),
            Some("main.tex")
        );
        assert_eq!(
            normalize_project_tex_path("/usr/local/texlive/2026/texmf-dist/tex/latex/base/article.cls"),
            None
        );
        assert_eq!(normalize_project_tex_path("./main.aux"), None);
        assert_eq!(normalize_project_tex_path("./custom.sty"), None);
    }

    #[test]
    fn serializes_compact_trace_json() {
        let mut tracer = ProseTracer::new(PathBuf::from("/tmp/unused.json"));
        tracer.record_file_open("./main.tex");
        tracer.record_file_open("./macros.tex");
        tracer.record_char("./main.tex", 12, 'H' as u32, false);
        tracer.record_char("./main.tex", 12, 'i' as u32, false);
        tracer.record_char("./main.tex", 15, 'A' as u32, true);
        let json = tracer.to_json();
        assert!(json.contains("\"schema_version\":1"));
        assert!(json.contains("\"macros.tex\":{\"lines\":{}}"));
        assert!(json.contains("\"12\":{\"d\":2,\"m\":0,\"s\":\"Hi\"}"));
        assert!(json.contains("\"15\":{\"d\":0,\"m\":1,\"s\":\"A\"}"));
    }
}
