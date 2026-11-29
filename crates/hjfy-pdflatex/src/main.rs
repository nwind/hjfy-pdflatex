//! `hjfy-pdflatex` CLI entry point.
//!
//! Strips `--cjk-*` configuration flags, initializes `hjfy-cjk-core`, ensures
//! Kpathsea locates the host TeX Live `texmf.cnf` and `pdflatex.fmt`, and
//! invokes the patched `pdfTeX 1.40.29` engine.

use std::env;
use std::ffi::{CString, c_char, c_int};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use hjfy_cjk_core::{CjkFontConfig, CjkLang, fonts::FontSpec};

fn main() -> ExitCode {
    let raw_args: Vec<String> = env::args().collect();

    let mut cjk_cfg = CjkFontConfig::from_env_and_defaults();
    let mut passthrough: Vec<String> = Vec::with_capacity(raw_args.len() + 2);
    let mut has_progname = false;

    // Set argv[0] to "pdflatex" so Kpathsea selects pdflatex.fmt & pdflatex paths.
    passthrough.push("pdflatex".to_owned());

    let mut i = 1;
    while i < raw_args.len() {
        let arg = &raw_args[i];
        if let Some(val) = take_opt(&raw_args, &mut i, "--cjk-serif") {
            cjk_cfg.serif = Some(FontSpec::new(val));
        } else if let Some(val) = take_opt(&raw_args, &mut i, "--cjk-serif-bold") {
            cjk_cfg.serif_bold = Some(FontSpec::new(val));
        } else if let Some(val) = take_opt(&raw_args, &mut i, "--cjk-sans") {
            cjk_cfg.sans = Some(FontSpec::new(val));
        } else if let Some(val) = take_opt(&raw_args, &mut i, "--cjk-sans-bold") {
            cjk_cfg.sans_bold = Some(FontSpec::new(val));
        } else if let Some(val) = take_opt(&raw_args, &mut i, "--cjk-mono") {
            cjk_cfg.mono = Some(FontSpec::new(val));
        } else if let Some(val) = take_opt(&raw_args, &mut i, "--cjk-italic") {
            cjk_cfg.italic = Some(FontSpec::new(val));
        } else if let Some(val) = take_opt(&raw_args, &mut i, "--cjk-lang") {
            cjk_cfg.lang = CjkLang::parse(&val);
        } else if let Some(val) = take_opt(&raw_args, &mut i, "--cjk-scale") {
            if let Ok(scale) = val.parse::<f64>()
                && (0.5..=1.5).contains(&scale)
            {
                cjk_cfg.scale = scale;
            }
        } else if let Some(val) = take_opt(&raw_args, &mut i, "--hjfy-trace-prose") {
            hjfy_cjk_core::prose_trace::enable_prose_trace(PathBuf::from(val));
        } else if let Some(val) = take_opt(&raw_args, &mut i, "--hjfy-dump-prose") {
            hjfy_cjk_core::prose_dump::enable_prose_dump(PathBuf::from(val));
        } else {
            if arg.starts_with("-progname") || arg.starts_with("--progname") {
                has_progname = true;
            }
            passthrough.push(arg.clone());
        }
        i += 1;
    }

    if !has_progname {
        // Insert -progname=pdflatex right after argv[0] unless --version/--help only.
        let is_info_flag = passthrough.len() == 2
            && matches!(
                passthrough[1].as_str(),
                "-version" | "--version" | "-help" | "--help"
            );
        if !is_info_flag {
            passthrough.insert(1, "-progname=pdflatex".to_owned());
        }
    }

    // Enable prose tracing / dumping from environment if not already enabled via CLI flag.
    if !hjfy_cjk_core::prose_trace::is_prose_trace_enabled()
        && let Ok(trace_path) = env::var("HJFY_TRACE_PROSE_OUT")
        && !trace_path.trim().is_empty()
    {
        hjfy_cjk_core::prose_trace::enable_prose_trace(PathBuf::from(trace_path));
    }
    if !hjfy_cjk_core::prose_dump::is_prose_dump_enabled()
        && let Ok(dump_path) = env::var("HJFY_DUMP_PROSE_OUT")
        && !dump_path.trim().is_empty()
    {
        hjfy_cjk_core::prose_dump::enable_prose_dump(PathBuf::from(dump_path));
    }

    // Ensure Kpathsea finds host TeX Live's texmf.cnf even when hjfy-pdflatex is
    // located outside the TeX Live bin directory.
    ensure_texmfcnf();

    // Initialize Rust CJK core (non-fatal if only running --version or pure English).
    if let Err(err) = hjfy_cjk_ffi::init_with_config(cjk_cfg) {
        eprintln!("[hjfy-pdflatex] warning: CJK font initialization failed: {err}");
    }

    let c_strings: Vec<CString> = passthrough
        .iter()
        .map(|s| CString::new(s.as_str()).expect("CLI arg contains interior NUL"))
        .collect();
    let mut c_ptrs: Vec<*mut c_char> = c_strings
        .iter()
        .map(|s| s.as_ptr() as *mut c_char)
        .collect();
    c_ptrs.push(std::ptr::null_mut());

    let argc = (c_ptrs.len() - 1) as c_int;
    let status = unsafe { hjfy_pdftex_sys::hjfy_pdftex_main(argc, c_ptrs.as_mut_ptr()) };
    hjfy_cjk_core::prose_trace::flush_prose_trace();
    hjfy_cjk_core::prose_dump::flush_prose_dump();
    ExitCode::from((status & 0xFF) as u8)
}

fn take_opt(args: &[String], idx: &mut usize, name: &str) -> Option<String> {
    let cur = &args[*idx];
    if let Some(rest) = cur.strip_prefix(&format!("{name}=")) {
        return Some(rest.to_owned());
    }
    if cur == name && *idx + 1 < args.len() {
        *idx += 1;
        return Some(args[*idx].clone());
    }
    None
}

fn ensure_texmfcnf() {
    if env::var_os("TEXMFCNF").is_some() {
        return;
    }

    let root = detect_texmfroot();
    if let Some(root) = root {
        let web2c = root.join("texmf-dist/web2c");
        if web2c.is_dir() {
            let sep = if cfg!(windows) { ";" } else { ":" };
            let val = format!("{}{}{}", root.display(), sep, web2c.display());
            // SAFETY: single-threaded before launching pdfTeX.
            unsafe {
                env::set_var("TEXMFCNF", &val);
                if env::var_os("TEXMFROOT").is_none() {
                    env::set_var("TEXMFROOT", &root);
                }
            }
        }
    }
}

fn detect_texmfroot() -> Option<PathBuf> {
    if let Ok(out) = Command::new("kpsewhich")
        .arg("-var-value=TEXMFROOT")
        .output()
        && out.status.success()
    {
        let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        if !s.is_empty() && Path::new(&s).is_dir() {
            return Some(PathBuf::from(s));
        }
    }
    for candidate in [
        "/usr/local/texlive/2026",
        "/usr/local/texlive/2025",
        "/usr/share/texlive",
    ] {
        let p = PathBuf::from(candidate);
        if p.join("texmf-dist/web2c/texmf.cnf").is_file() {
            return Some(p);
        }
    }
    None
}
