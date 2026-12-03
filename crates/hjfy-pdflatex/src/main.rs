//! `hjfy-pdflatex` CLI entry point.
//!
//! Strips `--cjk-*` configuration flags, initializes `hjfy-cjk-core`, ensures
//! Kpathsea locates the host TeX Live `texmf.cnf` and `pdflatex.fmt`, and
//! invokes the patched `pdfTeX 1.40.29` engine.

mod fmt_compat;
mod multipass;

use std::env;
use std::ffi::{CString, c_char, c_int};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use hjfy_cjk_core::{CjkFontConfig, CjkLang, fonts::FontSpec};

fn main() -> ExitCode {
    let raw_args: Vec<String> = env::args().collect();

    let mut cjk_cfg = CjkFontConfig::from_env_and_defaults();
    let mut docx_out: Option<PathBuf> = None;
    let mut docx_only = false;
    let mut docx_no_raster = false;
    let mut docx_single_col = false;
    let mut no_multipass = false;
    let mut passthrough: Vec<String> = Vec::with_capacity(raw_args.len() + 3);
    let mut has_progname = false;
    let mut progname_val = "pdflatex".to_owned();
    let mut has_fmt = false;

    // Set argv[0] to "pdflatex" on Unix so Kpathsea selects pdflatex.fmt & paths.
    // On Windows, Win32 kpathsea calls SearchPath() on argv[0] and aborts if it
    // does not resolve to an existing executable, so pass the real binary path
    // (compilations still receive `-progname=pdflatex` below).
    let argv0 = if cfg!(windows) {
        env::current_exe()
            .ok()
            .and_then(|p| p.into_os_string().into_string().ok())
            .unwrap_or_else(|| raw_args[0].clone())
    } else {
        "pdflatex".to_owned()
    };
    passthrough.push(argv0);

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
        } else if let Some(val) = take_opt(&raw_args, &mut i, "--hjfy-docx") {
            docx_out = Some(PathBuf::from(val));
        } else if arg == "--hjfy-docx-only" {
            docx_only = true;
        } else if arg == "--hjfy-docx-no-raster" {
            docx_no_raster = true;
        } else if arg == "--hjfy-docx-single-column" {
            docx_single_col = true;
        } else if arg == "--hjfy-no-multipass" {
            no_multipass = true;
        } else {
            if let Some(v) = arg
                .strip_prefix("-progname=")
                .or_else(|| arg.strip_prefix("--progname="))
            {
                has_progname = true;
                progname_val = v.to_owned();
            } else if arg == "-progname" || arg == "--progname" {
                has_progname = true;
                if i + 1 < raw_args.len() {
                    progname_val = raw_args[i + 1].clone();
                }
            }
            if arg.starts_with("-fmt")
                || arg.starts_with("--fmt")
                || arg.starts_with("-efmt")
                || arg.starts_with("--efmt")
                || arg == "-ini"
                || arg == "--ini"
                || arg.starts_with('&')
            {
                has_fmt = true;
            }
            passthrough.push(arg.clone());
        }
        i += 1;
    }

    // Insert -progname=pdflatex and -fmt=pdflatex right after argv[0] unless --version/--help only.
    // On Windows argv[0] must be the real executable path (`hjfy-pdflatex.exe`) for Win32
    // kpathsea SearchPath(), so `-fmt=pdflatex` is required to preload `pdflatex.fmt`
    // instead of `hjfy-pdflatex.fmt`.
    let is_info_flag = passthrough.len() == 2
        && matches!(
            passthrough[1].as_str(),
            "-version" | "--version" | "-help" | "--help"
        );
    if !is_info_flag {
        if !has_fmt {
            passthrough.insert(1, "-fmt=pdflatex".to_owned());
        }
        if !has_progname {
            passthrough.insert(1, "-progname=pdflatex".to_owned());
        }
    }

    // Enable prose tracing / dumping / docx export from environment if not set via CLI.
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
    if docx_out.is_none()
        && let Ok(env_docx) = env::var("HJFY_DOCX_OUT")
        && !env_docx.trim().is_empty()
    {
        docx_out = Some(PathBuf::from(env_docx));
    }
    if docx_out.is_none() && docx_only {
        docx_out = derive_default_docx_path(&passthrough);
    }

    // In DOCX mode, automatically orchestrate multi-pass convergence and deterministic
    // bibtex/biber invocation unless `--hjfy-no-multipass` or internal child pass.
    let is_internal_child = env::var_os(multipass::INTERNAL_SINGLE_PASS_ENV).is_some();
    if !is_internal_child
        && !no_multipass
        && let Some(ref out_path) = docx_out
        && let Some(target) = multipass::resolve_job_target(&passthrough)
    {
        return multipass::run_multipass_docx(
            &raw_args,
            &target,
            out_path,
            docx_only,
            docx_no_raster,
            docx_single_col,
        );
    }

    if let Some(out_path) = docx_out {
        let mut cfg = hjfy_docx::DocxConfig::new(out_path);
        cfg.docx_only = docx_only;
        cfg.enable_pdf_raster = !docx_no_raster;
        cfg.force_single_column = docx_single_col;
        hjfy_docx::enable_docx(cfg);
    }

    // Ensure Kpathsea finds host TeX Live's texmf.cnf even when hjfy-pdflatex is
    // located outside the TeX Live bin directory.
    ensure_texmfcnf();

    // If the host `pdflatex.fmt` is missing or built by an older pdfTeX version
    // (different string pool checksum), transparently build and use a private
    // cached `pdflatex.fmt` without modifying host/user TeX Live format files.
    if !is_info_flag && !has_fmt {
        set_process_env("engine", "pdftex");
        if let Some(cached_fmt) =
            fmt_compat::resolve_compatible_pdflatex_fmt(&passthrough[0], &progname_val)
        {
            let fmt_stem = cached_fmt.with_extension("");
            let fmt_arg = format!("-fmt={}", format_kpathsea_path(&fmt_stem));
            if let Some(slot) = passthrough.iter_mut().find(|a| *a == "-fmt=pdflatex") {
                *slot = fmt_arg;
            }
        }
    }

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
    if let Err(err) = hjfy_docx::finalize_docx() {
        eprintln!("[hjfy-pdflatex] error: failed to write docx: {err}");
    }
    ExitCode::from((status & 0xFF) as u8)
}

fn derive_default_docx_path(passthrough: &[String]) -> Option<PathBuf> {
    let mut out_dir: Option<PathBuf> = None;
    let mut jobname: Option<String> = None;
    let mut input_tex: Option<String> = None;
    let mut i = 1;
    while i < passthrough.len() {
        let a = &passthrough[i];
        if let Some(v) = a.strip_prefix("-output-directory=").or_else(|| a.strip_prefix("--output-directory=")) {
            out_dir = Some(PathBuf::from(v));
        } else if (a == "-output-directory" || a == "--output-directory") && i + 1 < passthrough.len() {
            i += 1;
            out_dir = Some(PathBuf::from(&passthrough[i]));
        } else if let Some(v) = a.strip_prefix("-jobname=").or_else(|| a.strip_prefix("--jobname=")) {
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
    let fname = format!("{stem}.docx");
    Some(match out_dir {
        Some(dir) => dir.join(fname),
        None => PathBuf::from(fname),
    })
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

fn set_process_env(key: &str, val: &str) {
    // SAFETY: called single-threaded before launching pdfTeX.
    unsafe {
        env::set_var(key, val);
    }

    // On Windows, Rust's `std::env::set_var` calls Win32 `SetEnvironmentVariableW`,
    // which does NOT update the C runtime (`msvcrt.dll`) `environ` block read by
    // `libkpathsea.a`'s `getenv()`. Sync via `_putenv` so pdfTeX/kpathsea sees it.
    #[cfg(windows)]
    {
        unsafe extern "C" {
            fn _putenv(envstring: *const c_char) -> c_int;
        }
        if let Ok(entry) = CString::new(format!("{key}={val}")) {
            unsafe {
                _putenv(entry.as_ptr());
            }
        }
    }
}

fn format_kpathsea_path(path: &Path) -> String {
    let s = path.to_string_lossy();
    if cfg!(windows) {
        s.replace('\\', "/")
    } else {
        s.into_owned()
    }
}

fn ensure_texmfcnf() {
    if env::var_os("TEXMFCNF").is_some() {
        return;
    }

    let root = detect_texmfroot();
    if let Some(root) = root {
        let web2c = root.join("texmf-dist").join("web2c");
        if web2c.is_dir() {
            let sep = if cfg!(windows) { ";" } else { ":" };
            let root_str = format_kpathsea_path(&root);
            let web2c_str = format_kpathsea_path(&web2c);
            let mut cnf_dirs = Vec::with_capacity(3);
            if cfg!(unix) && root == Path::new("/usr/share/texlive") {
                let etc_web2c = Path::new("/etc/texmf/web2c");
                if etc_web2c.is_dir() {
                    cnf_dirs.push(format_kpathsea_path(etc_web2c));
                }
            }
            cnf_dirs.push(root_str.clone());
            cnf_dirs.push(web2c_str);
            let val = cnf_dirs.join(sep);
            set_process_env("TEXMFCNF", &val);
            if env::var_os("TEXMFROOT").is_none() {
                set_process_env("TEXMFROOT", &root_str);
            }
            if env::var_os("TEXMFLOCAL").is_none()
                && let Some(parent) = root.parent()
            {
                let local = parent.join("texmf-local");
                if local.is_dir() {
                    set_process_env("TEXMFLOCAL", &format_kpathsea_path(&local));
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

    // Fallback: locate `pdflatex` on PATH and walk up `.../bin/<arch>` -> `<TEXMFROOT>`.
    if let Some(path_var) = env::var_os("PATH") {
        let bin_name = if cfg!(windows) {
            "pdflatex.exe"
        } else {
            "pdflatex"
        };
        for dir in env::split_paths(&path_var) {
            if dir.join(bin_name).is_file() {
                for ancestor in dir.ancestors().skip(1).take(3) {
                    if ancestor.join("texmf-dist").join("web2c").join("texmf.cnf").is_file() {
                        return Some(ancestor.to_path_buf());
                    }
                }
            }
        }
    }

    let candidates: &[&str] = if cfg!(windows) {
        &[r"C:\texlive\2026", r"C:\texlive\2025", r"C:\texlive\2024"]
    } else {
        &[
            "/usr/local/texlive/2026",
            "/usr/local/texlive/2025",
            "/usr/share/texlive",
        ]
    };
    for candidate in candidates {
        let p = PathBuf::from(candidate);
        if p.join("texmf-dist").join("web2c").join("texmf.cnf").is_file() {
            return Some(p);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_process_env_is_visible_to_c_getenv() {
        unsafe extern "C" {
            fn getenv(name: *const c_char) -> *const c_char;
        }
        let key = "HJFY_TEST_C_ENV_SYNC";
        let expected = "C:/texlive/2026;C:/texlive/2026/texmf-dist/web2c";
        set_process_env(key, expected);

        let c_key = CString::new(key).unwrap();
        let ptr = unsafe { getenv(c_key.as_ptr()) };
        assert!(!ptr.is_null(), "C getenv() did not see {key}");
        let got = unsafe { std::ffi::CStr::from_ptr(ptr) }
            .to_str()
            .expect("valid UTF-8");
        assert_eq!(got, expected);
    }
}
