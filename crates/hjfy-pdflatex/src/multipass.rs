//! Automatic multi-pass convergence and deterministic `bibtex`/`biber`
//! orchestration for `hjfy-pdflatex` DOCX mode.
//!
//! Because `pdfTeX` relies on process-global C state and terminates via `uexit()`,
//! the parent `hjfy-pdflatex` process spawns child single-pass invocations of
//! itself (marked with `HJFY_INTERNAL_SINGLE_PASS=1`) until `.aux`/`.log`
//! converge (up to `MAX_PASSES = 5`).
//!
//! Bibliography tool detection is strictly conservative:
//! - Detects `biber` only when `<jobname>.bcf` exists AND references at least
//!   one existing `.bib` file on disk.
//! - Detects `bibtex` only when `<jobname>.aux` contains `\bibdata`,
//!   `\bibstyle`, and `\citation` AND at least one referenced `.bib` file exists
//!   on disk.
//! - Preserves pre-bundled arXiv `.bbl` files unless citations remain undefined
//!   after Pass 2.
//! - Any `bibtex`/`biber` failure is logged as a non-fatal notice so compilation
//!   never aborts due to bibliography tooling issues.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

pub const INTERNAL_SINGLE_PASS_ENV: &str = "HJFY_INTERNAL_SINGLE_PASS";
const MAX_PASSES: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BibTool {
    Biber,
    Bibtex,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AuxBibInfo {
    pub bibdata: Vec<String>,
    pub has_bibstyle: bool,
    pub has_citations: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RerunNeeds {
    pub undefined_citations: bool,
    pub needs_biber: bool,
    pub rerun_latex: bool,
}

/// Resolved target info extracted from the passthrough `pdflatex` CLI arguments.
#[derive(Debug, Clone)]
pub struct JobTarget {
    pub out_dir: PathBuf,
    pub jobname: String,
}

pub fn resolve_job_target(passthrough: &[String]) -> Option<JobTarget> {
    let mut out_dir: Option<PathBuf> = None;
    let mut jobname: Option<String> = None;
    let mut input_tex: Option<String> = None;

    let mut i = 1;
    while i < passthrough.len() {
        let a = &passthrough[i];
        if let Some(v) = a
            .strip_prefix("-output-directory=")
            .or_else(|| a.strip_prefix("--output-directory="))
        {
            out_dir = Some(PathBuf::from(v));
        } else if (a == "-output-directory" || a == "--output-directory")
            && i + 1 < passthrough.len()
        {
            i += 1;
            out_dir = Some(PathBuf::from(&passthrough[i]));
        } else if let Some(v) = a
            .strip_prefix("-jobname=")
            .or_else(|| a.strip_prefix("--jobname="))
        {
            jobname = Some(v.to_owned());
        } else if (a == "-jobname" || a == "--jobname") && i + 1 < passthrough.len() {
            i += 1;
            jobname = Some(passthrough[i].clone());
        } else if !a.starts_with('-') && !a.starts_with('\\') {
            input_tex = Some(a.clone());
        }
        i += 1;
    }

    let stem = jobname.or_else(|| {
        input_tex.and_then(|s| {
            Path::new(&s)
                .file_stem()
                .map(|st| st.to_string_lossy().into_owned())
        })
    })?;

    Some(JobTarget {
        out_dir: out_dir.unwrap_or_else(|| PathBuf::from(".")),
        jobname: stem,
    })
}

/// Runs automatic multi-pass convergence + optional `bibtex`/`biber`, exporting
/// the final converged `.docx` on the last pass.
pub fn run_multipass_docx(
    raw_args: &[String],
    target: &JobTarget,
    docx_out: &Path,
    docx_only: bool,
    docx_no_raster: bool,
    docx_single_col: bool,
) -> ExitCode {
    let exe = match env::current_exe() {
        Ok(p) => p,
        Err(err) => {
            eprintln!("[hjfy-pdflatex] warning: cannot resolve current_exe for multipass: {err}");
            return ExitCode::from(1);
        }
    };
    let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let base_args = strip_docx_flags(&raw_args[1..]);

    let aux_path = target.out_dir.join(format!("{}.aux", target.jobname));
    let bbl_path = target.out_dir.join(format!("{}.bbl", target.jobname));
    let log_path = target.out_dir.join(format!("{}.log", target.jobname));
    let pdf_path = target.out_dir.join(format!("{}.pdf", target.jobname));

    let aux_existed_initially = aux_path.is_file();
    let bbl_existed_initially = bbl_path.is_file();
    let mut prev_fp = aux_fingerprint(&target.out_dir, &target.jobname);

    let mut bib_ran = false;
    let mut docx_written = false;
    let mut last_status = 0i32;

    for pass in 1..=MAX_PASSES {
        // Decide whether this pass should emit the DOCX directly.
        // - If `.aux` already existed on pass 1, we can optimistically emit DOCX on pass 1
        //   (if already converged, we finish in 1 pass!).
        // - On a clean directory (no `.aux`), skip DOCX on pass 1 so we don't waste work
        //   before `.aux`/`.bbl` are populated.
        let emit_docx_now = pass > 1 || aux_existed_initially;
        let is_final_allowed = pass == MAX_PASSES;

        let status = spawn_single_pass(
            &exe,
            &base_args,
            if emit_docx_now { Some(docx_out) } else { None },
            docx_only && emit_docx_now,
            docx_no_raster,
            docx_single_col,
        );
        last_status = status;
        if emit_docx_now && docx_out.is_file() {
            docx_written = true;
        }

        // If pass 1 failed fatally without producing even an `.aux` file, stop immediately.
        if pass == 1 && status != 0 && !aux_path.is_file() {
            return ExitCode::from((status & 0xFF) as u8);
        }

        let log_text = fs::read_to_string(&log_path).unwrap_or_default();
        let needs = inspect_log_needs(&log_text);
        let cur_fp = aux_fingerprint(&target.out_dir, &target.jobname);
        let aux_changed = cur_fp != prev_fp;
        prev_fp = cur_fp;

        // 1. Check if we should run bibtex or biber.
        //    - If `.bbl` does not exist yet: run immediately after Pass 1 when deterministically detected.
        //    - If `.bbl` already existed before we started: only run bib if Pass 2+ STILL reports
        //      undefined citations or explicit Biber rerun request (protects hand-edited arXiv `.bbl`s).
        let should_try_bib = !bib_ran
            && (!bbl_path.is_file()
                || (bbl_existed_initially
                    && pass >= 2
                    && (needs.undefined_citations || needs.needs_biber)));

        if should_try_bib
            && let Some(tool) = detect_bib_tool(&target.out_dir, &cwd, &target.jobname, &log_text)
        {
            bib_ran = true;
            if run_bib_tool(tool, &target.out_dir, &cwd, &target.jobname) {
                // Force at least one more pass (and ensure DOCX is emitted after bib resolves).
                if !is_final_allowed {
                    docx_written = false;
                    continue;
                }
            }
        }

        // 2. Check convergence.
        let converged =
            docx_written && !aux_changed && !needs.rerun_latex && !needs.undefined_citations;
        if converged || is_final_allowed {
            break;
        }
    }

    // Guarantee a DOCX pass ran if loop ended without writing DOCX (e.g. MAX_PASSES edge case).
    if !docx_written && aux_path.is_file() {
        last_status = spawn_single_pass(
            &exe,
            &base_args,
            Some(docx_out),
            docx_only,
            docx_no_raster,
            docx_single_col,
        );
    }

    // In `--hjfy-docx-only` mode, ensure no intermediate PDF remains on disk.
    if docx_only && docx_out.is_file() && pdf_path.is_file() {
        let _ = fs::remove_file(&pdf_path);
    }

    ExitCode::from((last_status & 0xFF) as u8)
}

fn spawn_single_pass(
    exe: &Path,
    base_args: &[String],
    docx_out: Option<&Path>,
    docx_only: bool,
    docx_no_raster: bool,
    docx_single_col: bool,
) -> i32 {
    let mut cmd = Command::new(exe);
    cmd.env(INTERNAL_SINGLE_PASS_ENV, "1");
    if docx_out.is_none() {
        // Clear env var in child so intermediate passes don't export DOCX prematurely.
        cmd.env_remove("HJFY_DOCX_OUT");
    }
    if let Some(p) = docx_out {
        cmd.arg(format!("--hjfy-docx={}", p.display()));
    }
    if docx_only {
        cmd.arg("--hjfy-docx-only");
    }
    if docx_no_raster {
        cmd.arg("--hjfy-docx-no-raster");
    }
    if docx_single_col {
        cmd.arg("--hjfy-docx-single-column");
    }
    cmd.args(base_args);

    match cmd.status() {
        Ok(st) => st.code().unwrap_or(1),
        Err(err) => {
            eprintln!("[hjfy-pdflatex] error: failed to spawn pass: {err}");
            1
        }
    }
}

fn strip_docx_flags(args: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len());
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a.starts_with("--hjfy-docx=") {
            // strip
        } else if a == "--hjfy-docx" {
            i += 1; // skip value
        } else if a == "--hjfy-docx-only"
            || a == "--hjfy-docx-no-raster"
            || a == "--hjfy-docx-single-column"
            || a == "--hjfy-no-multipass"
        {
            // strip
        } else {
            out.push(a.clone());
        }
        i += 1;
    }
    out
}

pub fn parse_aux_bib_info(aux_text: &str) -> AuxBibInfo {
    let mut info = AuxBibInfo::default();
    for line in aux_text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("\\bibdata{")
            && let Some(inner) = rest.strip_suffix('}')
        {
            for item in inner.split(',') {
                let s = item.trim();
                if !s.is_empty() && !info.bibdata.iter().any(|x| x == s) {
                    info.bibdata.push(s.to_owned());
                }
            }
        } else if t.starts_with("\\bibstyle{") {
            info.has_bibstyle = true;
        } else if t.starts_with("\\citation{") || t.starts_with("\\abx@aux@cite") {
            info.has_citations = true;
        }
    }
    info
}

pub fn parse_bcf_datasources(bcf_text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = bcf_text;
    while let Some(idx) = rest.find("<bcf:datasource") {
        rest = &rest[idx..];
        let Some(gt) = rest.find('>') else {
            break;
        };
        rest = &rest[gt + 1..];
        let Some(end) = rest.find("</bcf:datasource>") else {
            break;
        };
        let ds = rest[..end].trim();
        if !ds.is_empty() && !out.iter().any(|x| x == ds) {
            out.push(ds.to_owned());
        }
        rest = &rest[end + "</bcf:datasource>".len()..];
    }
    out
}

pub fn inspect_log_needs(log_text: &str) -> RerunNeeds {
    let mut needs = RerunNeeds::default();
    if log_text.contains("Please (re)run Biber") {
        needs.needs_biber = true;
        needs.rerun_latex = true;
    }
    if log_text.contains("There were undefined citations")
        || log_text.contains("Citation `")
        || log_text.contains("natbib Warning: Citation")
        || log_text.contains("Empty `thebibliography' environment")
        || log_text.contains("Empty 'thebibliography' environment")
    {
        needs.undefined_citations = true;
        needs.rerun_latex = true;
    }
    if log_text.contains("Rerun to get cross-references right")
        || log_text.contains("Rerun to get citations correct")
        || log_text.contains("Rerun to get outlines right")
        || log_text.contains("Rerun to get bibliographical references right")
        || log_text.contains("Label(s) may have changed")
        || log_text.contains("There were undefined references")
        || log_text.contains("Please rerun LaTeX")
    {
        needs.rerun_latex = true;
    }
    needs
}

pub fn detect_bib_tool(
    out_dir: &Path,
    work_dir: &Path,
    jobname: &str,
    log_text: &str,
) -> Option<BibTool> {
    // 1. Deterministic Biber check: `<jobname>.bcf` exists AND cites an existing `.bib`.
    let bcf_path = out_dir.join(format!("{jobname}.bcf"));
    if bcf_path.is_file()
        && let Ok(bcf) = fs::read_to_string(&bcf_path)
    {
        let sources = parse_bcf_datasources(&bcf);
        let has_existing_bib = sources.iter().any(|s| bib_file_exists(s, out_dir, work_dir));
        if has_existing_bib || (log_text.contains("Please (re)run Biber") && !sources.is_empty() && has_existing_bib) {
            return Some(BibTool::Biber);
        }
        // `.bcf` present means biblatex is in charge; never fall back to bibtex if bib files are absent.
        return None;
    }

    // 2. Deterministic BibTeX check: `<jobname>.aux` has \bibdata + \bibstyle + \citation
    //    AND at least one referenced `.bib` file actually exists on disk.
    let aux_path = out_dir.join(format!("{jobname}.aux"));
    if aux_path.is_file()
        && let Ok(aux) = fs::read_to_string(&aux_path)
    {
        let info = parse_aux_bib_info(&aux);
        if info.has_bibstyle
            && info.has_citations
            && !info.bibdata.is_empty()
            && info
                .bibdata
                .iter()
                .any(|name| bib_file_exists(name, out_dir, work_dir))
        {
            return Some(BibTool::Bibtex);
        }
    }

    None
}

fn bib_file_exists(name: &str, out_dir: &Path, work_dir: &Path) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return false;
    }
    let with_ext = if trimmed.to_ascii_lowercase().ends_with(".bib") {
        trimmed.to_owned()
    } else {
        format!("{trimmed}.bib")
    };
    for base in [work_dir, out_dir] {
        if base.join(trimmed).is_file() || base.join(&with_ext).is_file() {
            return true;
        }
    }
    Path::new(trimmed).is_file() || Path::new(&with_ext).is_file()
}

fn run_bib_tool(tool: BibTool, out_dir: &Path, work_dir: &Path, jobname: &str) -> bool {
    let bin_name = match tool {
        BibTool::Biber => "biber",
        BibTool::Bibtex => "bibtex",
    };

    let mut cmd = Command::new(bin_name);
    match tool {
        BibTool::Bibtex => {
            cmd.current_dir(out_dir);
            if out_dir != work_dir {
                let sep = if cfg!(windows) { ";" } else { ":" };
                let cwd_str = work_dir.display().to_string();
                let bibinputs = match env::var("BIBINPUTS") {
                    Ok(v) if !v.is_empty() => format!("{cwd_str}{sep}{v}"),
                    _ => format!("{cwd_str}{sep}"),
                };
                let bstinputs = match env::var("BSTINPUTS") {
                    Ok(v) if !v.is_empty() => format!("{cwd_str}{sep}{v}"),
                    _ => format!("{cwd_str}{sep}"),
                };
                cmd.env("BIBINPUTS", bibinputs);
                cmd.env("BSTINPUTS", bstinputs);
            }
            cmd.arg(jobname);
        }
        BibTool::Biber => {
            cmd.current_dir(work_dir);
            if out_dir != Path::new(".") && out_dir != work_dir {
                cmd.arg("--output-directory").arg(out_dir);
                cmd.arg("--input-directory").arg(out_dir);
            }
            cmd.arg(jobname);
        }
    }

    match cmd.output() {
        Ok(out) => {
            if !out.status.success() {
                eprintln!(
                    "[hjfy-pdflatex] note: auto `{bin_name}` exited with {}; continuing compilation",
                    out.status
                );
            }
            // Even when bibtex emits non-fatal warnings (rc=1) it still writes a usable `.bbl`.
            out_dir.join(format!("{jobname}.bbl")).is_file()
        }
        Err(err) => {
            eprintln!("[hjfy-pdflatex] note: `{bin_name}` unavailable ({err}); skipping");
            false
        }
    }
}

fn aux_fingerprint(out_dir: &Path, jobname: &str) -> Option<u64> {
    let mut hash: u64 = 0xcbf29ce484222325;
    let mut any = false;
    for ext in ["aux", "toc", "out", "bbl"] {
        let p = out_dir.join(format!("{jobname}.{ext}"));
        if let Ok(bytes) = fs::read(&p) {
            any = true;
            for b in ext.bytes() {
                hash ^= u64::from(b);
                hash = hash.wrapping_mul(0x100000001b3);
            }
            for b in bytes {
                hash ^= u64::from(b);
                hash = hash.wrapping_mul(0x100000001b3);
            }
        }
    }
    if any { Some(hash) } else { None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bibtex_aux_and_bcf_datasources() {
        let aux = r#"\relax
\citation{smith2024}
\bibstyle{plain}
\bibdata{refs,extra}
"#;
        let info = parse_aux_bib_info(aux);
        assert!(info.has_bibstyle);
        assert!(info.has_citations);
        assert_eq!(info.bibdata, vec!["refs", "extra"]);

        let bcf = r#"<bcf:bibdata section="0">
  <bcf:datasource type="file" datatype="bibtex">references.bib</bcf:datasource>
</bcf:bibdata>"#;
        assert_eq!(parse_bcf_datasources(bcf), vec!["references.bib"]);
    }

    #[test]
    fn detects_rerun_and_bib_needs_from_log() {
        let n1 = inspect_log_needs("LaTeX Warning: Label(s) may have changed. Rerun to get cross-references right.");
        assert!(n1.rerun_latex);
        assert!(!n1.needs_biber);

        let n2 = inspect_log_needs("Package biblatex Warning: Please (re)run Biber on the file:");
        assert!(n2.needs_biber);
        assert!(n2.rerun_latex);

        let n3 = inspect_log_needs("Output written on paper.pdf (5 pages).");
        assert!(!n3.rerun_latex);
        assert!(!n3.undefined_citations);
    }

    #[test]
    fn skips_bib_tool_when_bib_file_missing() {
        let dir = env::temp_dir().join("hjfy_unit_bib_detect");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("doc.aux"),
            "\\citation{a}\n\\bibstyle{plain}\n\\bibdata{missing_refs}\n",
        )
        .unwrap();
        assert_eq!(detect_bib_tool(&dir, &dir, "doc", ""), None);

        fs::write(dir.join("missing_refs.bib"), "@article{a, title={T}}\n").unwrap();
        assert_eq!(detect_bib_tool(&dir, &dir, "doc", ""), Some(BibTool::Bibtex));

        fs::write(
            dir.join("doc.bcf"),
            "<bcf:datasource type=\"file\">missing_refs.bib</bcf:datasource>",
        )
        .unwrap();
        assert_eq!(detect_bib_tool(&dir, &dir, "doc", ""), Some(BibTool::Biber));

        let _ = fs::remove_dir_all(&dir);
    }
}
