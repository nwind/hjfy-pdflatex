//! Automatic `pdflatex.fmt` compatibility detection and private caching.
//!
//! `hjfy-pdflatex` embeds TeX Live 2026 `pdfTeX 1.40.29` whose compiled-in
//! string pool checksum is `312141437`. When running against an older host
//! TeX Live installation (e.g., Debian/Ubuntu `apt` packages or TL 2021–2025),
//! the host's `/var/lib/texmf/web2c/pdftex/pdflatex.fmt` has a different string
//! pool checksum and would fail with:
//! `made by different executable version, strings are different`.
//!
//! Before invoking `hjfy_pdftex_main()`, this module:
//! 1. Probes the host's resolved `pdflatex.fmt` using an isolated `kpathsea`
//!    instance and validates its gzip-compressed `.fmt` header in-memory.
//! 2. On a compatible host (TeX Live 2026), returns `None` immediately with
//!    zero extra process spawns.
//! 3. On an incompatible or missing `pdflatex.fmt` (when `pdflatex.ini` is
//!    available), builds and caches a private compatible `pdflatex.fmt` using
//!    `hjfy-pdflatex -ini` under the user's cache directory (never touching
//!    system or `~/.texmf-var` format files so stock `pdflatex` remains intact).

use std::env;
use std::ffi::{CStr, CString, c_void};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

/// Constants checked by `loadfmtfile()` in `crates/hjfy-pdftex-sys/csrc/pdftexini.c`.
pub const FMT_MAGIC: u32 = 1_462_916_184; // "W2TX" (0x57325458)
pub const FMT_ENGINE: &[u8] = b"pdftex";
pub const FMT_POOL_CHECKSUM: u32 = 312_141_437; // 0x129AE67D (pdfTeX 1.40.29)
pub const FMT_MAX_HALFWORD: u32 = 268_435_455; // 0x0FFFFFFF
pub const FMT_EQTB_SIZE: u32 = 30_192;
pub const FMT_HASH_PRIME: u32 = 8_501;
pub const FMT_HYPH_PRIME: u32 = 607;

/// Internal guard set on the child `-ini` process to prevent recursion.
pub const INTERNAL_FMT_BUILD_ENV: &str = "HJFY_INTERNAL_FMT_BUILD";
/// Escape hatch to disable automatic format generation/caching.
pub const NO_AUTO_FMT_ENV: &str = "HJFY_NO_AUTO_FMT";
/// Optional override for the private `.fmt` cache root directory.
pub const FMT_CACHE_DIR_ENV: &str = "HJFY_FMT_CACHE_DIR";

/// Result of inspecting a `.fmt` file's header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FmtCheck {
    Compatible,
    Incompatible(String),
    Unreadable(String),
}

struct KpseProbe {
    handle: *mut c_void,
}

impl KpseProbe {
    fn open(argv0: &str, progname: &str) -> Option<Self> {
        let c_argv0 = CString::new(argv0).ok()?;
        let c_prog = CString::new(progname).ok()?;
        let handle = unsafe { hjfy_pdftex_sys::hjfy_kpse_open(c_argv0.as_ptr(), c_prog.as_ptr()) };
        if handle.is_null() {
            None
        } else {
            Some(Self { handle })
        }
    }

    fn find_file(&self, name: &str, is_fmt: bool) -> Option<PathBuf> {
        let c_name = CString::new(name).ok()?;
        let ptr = unsafe {
            hjfy_pdftex_sys::hjfy_kpse_find_file(self.handle, c_name.as_ptr(), i32::from(is_fmt))
        };
        if ptr.is_null() {
            return None;
        }
        let s = unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned();
        unsafe {
            hjfy_pdftex_sys::hjfy_kpse_free_str(ptr);
        }
        if s.is_empty() {
            None
        } else {
            Some(PathBuf::from(s))
        }
    }

    fn var_value(&self, var: &str) -> Option<String> {
        let c_var = CString::new(var).ok()?;
        let ptr = unsafe { hjfy_pdftex_sys::hjfy_kpse_var_value(self.handle, c_var.as_ptr()) };
        if ptr.is_null() {
            return None;
        }
        let s = unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned();
        unsafe {
            hjfy_pdftex_sys::hjfy_kpse_free_str(ptr);
        }
        if s.is_empty() { None } else { Some(s) }
    }
}

impl Drop for KpseProbe {
    fn drop(&mut self) {
        unsafe {
            hjfy_pdftex_sys::hjfy_kpse_close(self.handle);
        }
    }
}

/// Ensures a compatible `pdflatex.fmt` is available.
///
/// Returns:
/// - `None` if the host `pdflatex.fmt` is already compatible (fast path),
///   if auto-fmt is disabled, or if `pdflatex.ini` cannot be found.
/// - `Some(path)` pointing to a cached compatible `pdflatex.fmt` that should
///   be passed via `-fmt=...` when the host `pdflatex.fmt` is missing or
///   incompatible with `pdfTeX 1.40.29`.
pub fn resolve_compatible_pdflatex_fmt(argv0: &str, progname: &str) -> Option<PathBuf> {
    if env::var_os(INTERNAL_FMT_BUILD_ENV).is_some() {
        return None;
    }
    if env::var(NO_AUTO_FMT_ENV).is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true")) {
        return None;
    }

    let kpse = KpseProbe::open(argv0, progname)?;

    // 1. Check whether the default host `pdflatex.fmt` is already compatible.
    let mismatch_reason = match kpse.find_file("pdflatex.fmt", true) {
        Some(host_fmt) => match inspect_fmt_file(&host_fmt) {
            FmtCheck::Compatible => return None,
            FmtCheck::Incompatible(reason) => {
                format!("{} ({reason})", host_fmt.display())
            }
            FmtCheck::Unreadable(reason) => {
                format!("{} ({reason})", host_fmt.display())
            }
        },
        None => "host pdflatex.fmt not found".to_owned(),
    };

    // 2. Verify `pdflatex.ini` exists before attempting to build a cached format.
    let pdflatex_ini = kpse.find_file("pdflatex.ini", false)?;
    let latex_ltx = kpse.find_file("latex.ltx", false);
    let language_dat = kpse.find_file("language.dat", false);
    let texmfroot = kpse
        .var_value("TEXMFROOT")
        .or_else(|| env::var("TEXMFROOT").ok())
        .or_else(|| env::var("TEXMFCNF").ok())
        .unwrap_or_default();

    drop(kpse);

    // 3. Compute cache key & check for an existing valid cached format.
    let key = compute_cache_key(
        &texmfroot,
        Some(&pdflatex_ini),
        latex_ltx.as_deref(),
        language_dat.as_deref(),
    );
    let subdir_name = format!("pdftex-1.40.29-{FMT_POOL_CHECKSUM}-{key:016x}");

    let cache_dir = prepare_cache_subdir(&subdir_name)?;
    let cached_fmt = cache_dir.join("pdflatex.fmt");
    if cached_fmt.is_file() && inspect_fmt_file(&cached_fmt) == FmtCheck::Compatible {
        return Some(cached_fmt);
    }

    // 4. Cold miss: build the private format once into an isolated staging dir.
    eprintln!(
        "[hjfy-pdflatex] host format incompatible ({mismatch_reason}); building cached pdflatex.fmt..."
    );
    match build_cached_fmt(&cache_dir, &cached_fmt) {
        Ok(path) => {
            eprintln!(
                "[hjfy-pdflatex] cached compatible pdflatex.fmt at {}",
                path.display()
            );
            Some(path)
        }
        Err(err) => {
            eprintln!("[hjfy-pdflatex] warning: failed to auto-build cached pdflatex.fmt: {err}");
            None
        }
    }
}

/// Inspects a `.fmt` file (gzip-compressed or uncompressed) for binary
/// compatibility with `hjfy-pdflatex` (`pdfTeX 1.40.29`).
pub fn inspect_fmt_file(path: &Path) -> FmtCheck {
    let mut file = match File::open(path) {
        Ok(f) => f,
        Err(err) => return FmtCheck::Unreadable(err.to_string()),
    };

    // Read up to 8 KiB: the first ~820 uncompressed header bytes typically
    // occupy < 500 compressed bytes due to the repetitive xord/xchr/xprn tables.
    let mut raw = vec![0u8; 8192];
    let mut total = 0usize;
    while total < raw.len() {
        match file.read(&mut raw[total..]) {
            Ok(0) => break,
            Ok(n) => total += n,
            Err(err) => return FmtCheck::Unreadable(err.to_string()),
        }
    }
    raw.truncate(total);

    if raw.is_empty() {
        return FmtCheck::Incompatible("empty format file".to_owned());
    }

    if raw.len() >= 2 && raw[0] == 0x1f && raw[1] == 0x8b {
        let mut inflated = vec![0u8; 1280];
        let written = unsafe {
            hjfy_pdftex_sys::hjfy_zlib_inflate_prefix(
                raw.as_ptr(),
                raw.len(),
                inflated.as_mut_ptr(),
                inflated.len(),
            )
        };
        if written <= 0 {
            return FmtCheck::Incompatible("failed to inflate gzip format header".to_owned());
        }
        parse_fmt_header(&inflated[..written as usize])
    } else {
        parse_fmt_header(&raw[..raw.len().min(1280)])
    }
}

/// Validates the big-endian uncompressed Web2C `.fmt` header bytes.
pub fn parse_fmt_header(header: &[u8]) -> FmtCheck {
    let read_u32 = |off: usize| -> Option<u32> {
        let slice = header.get(off..off + 4)?;
        Some(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
    };

    let Some(magic) = read_u32(0) else {
        return FmtCheck::Incompatible("header shorter than 4 bytes".to_owned());
    };
    if magic != FMT_MAGIC {
        return FmtCheck::Incompatible(format!(
            "magic mismatch (found 0x{magic:08x}, expected 0x{FMT_MAGIC:08x})"
        ));
    }

    let Some(engine_len_u32) = read_u32(4) else {
        return FmtCheck::Incompatible("missing engine length".to_owned());
    };
    let engine_len = engine_len_u32 as usize;
    if engine_len == 0 || engine_len > 256 {
        return FmtCheck::Incompatible(format!("invalid engine length {engine_len}"));
    }

    let pool_off = 8 + engine_len;
    let Some(engine_bytes) = header.get(8..pool_off) else {
        return FmtCheck::Incompatible("truncated engine name".to_owned());
    };
    let nul_pos = engine_bytes
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(engine_bytes.len());
    let engine_name = &engine_bytes[..nul_pos];
    if engine_name != FMT_ENGINE {
        return FmtCheck::Incompatible(format!(
            "engine mismatch (found '{}', expected 'pdftex')",
            String::from_utf8_lossy(engine_name)
        ));
    }

    let Some(pool_checksum) = read_u32(pool_off) else {
        return FmtCheck::Incompatible("missing string pool checksum".to_owned());
    };
    if pool_checksum != FMT_POOL_CHECKSUM {
        return FmtCheck::Incompatible(format!(
            "string pool checksum mismatch (found {pool_checksum}, expected {FMT_POOL_CHECKSUM})"
        ));
    }

    // Validate the structural constants right after xord[256] + xchr[256] + xprn[256].
    let table_off = pool_off + 4 + 768;
    if let (
        Some(max_halfword),
        Some(_hash_high),
        Some(etex_mode),
        Some(mem_bot),
        Some(_mem_top),
        Some(eqtb_size),
        Some(hash_prime),
        Some(hyph_prime),
    ) = (
        read_u32(table_off),
        read_u32(table_off + 4),
        read_u32(table_off + 8),
        read_u32(table_off + 12),
        read_u32(table_off + 16),
        read_u32(table_off + 20),
        read_u32(table_off + 24),
        read_u32(table_off + 28),
    ) {
        if max_halfword != FMT_MAX_HALFWORD {
            return FmtCheck::Incompatible(format!("max_halfword mismatch ({max_halfword})"));
        }
        if etex_mode > 1 {
            return FmtCheck::Incompatible(format!("invalid eTeXmode ({etex_mode})"));
        }
        if mem_bot != 0 {
            return FmtCheck::Incompatible(format!("mem_bot mismatch ({mem_bot})"));
        }
        if eqtb_size != FMT_EQTB_SIZE {
            return FmtCheck::Incompatible(format!(
                "eqtb size mismatch (found {eqtb_size}, expected {FMT_EQTB_SIZE})"
            ));
        }
        if hash_prime != FMT_HASH_PRIME {
            return FmtCheck::Incompatible(format!("hash_prime mismatch ({hash_prime})"));
        }
        if hyph_prime != FMT_HYPH_PRIME {
            return FmtCheck::Incompatible(format!("hyph_prime mismatch ({hyph_prime})"));
        }
    }

    FmtCheck::Compatible
}

fn resolve_cache_base_dir() -> PathBuf {
    if let Ok(custom) = env::var(FMT_CACHE_DIR_ENV) {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }

    #[cfg(target_os = "macos")]
    if let Some(home) = env::var_os("HOME")
        && !home.is_empty()
    {
        return PathBuf::from(home)
            .join("Library")
            .join("Caches")
            .join("hjfy-pdflatex")
            .join("fmt");
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(xdg) = env::var_os("XDG_CACHE_HOME")
            && !xdg.is_empty()
        {
            return PathBuf::from(xdg).join("hjfy-pdflatex").join("fmt");
        }
        if let Some(home) = env::var_os("HOME")
            && !home.is_empty()
        {
            return PathBuf::from(home)
                .join(".cache")
                .join("hjfy-pdflatex")
                .join("fmt");
        }
    }

    #[cfg(windows)]
    {
        if let Some(local) = env::var_os("LOCALAPPDATA")
            && !local.is_empty()
        {
            return PathBuf::from(local).join("hjfy-pdflatex").join("fmt");
        }
        if let Some(profile) = env::var_os("USERPROFILE")
            && !profile.is_empty()
        {
            return PathBuf::from(profile)
                .join(".cache")
                .join("hjfy-pdflatex")
                .join("fmt");
        }
    }

    env::temp_dir().join("hjfy-pdflatex-fmt")
}

fn prepare_cache_subdir(subdir_name: &str) -> Option<PathBuf> {
    let primary = resolve_cache_base_dir().join(subdir_name);
    if fs::create_dir_all(&primary).is_ok() {
        return Some(primary);
    }
    let fallback = env::temp_dir().join("hjfy-pdflatex-fmt").join(subdir_name);
    if fs::create_dir_all(&fallback).is_ok() {
        return Some(fallback);
    }
    None
}

fn compute_cache_key(
    texmfroot: &str,
    pdflatex_ini: Option<&Path>,
    latex_ltx: Option<&Path>,
    language_dat: Option<&Path>,
) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    let mut mix = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x100000001b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x100000001b3);
    };

    mix(&FMT_POOL_CHECKSUM.to_be_bytes());
    mix(texmfroot.as_bytes());
    for file in [pdflatex_ini, latex_ltx, language_dat].into_iter().flatten() {
        mix(file.to_string_lossy().as_bytes());
        if let Ok(meta) = fs::metadata(file) {
            mix(&meta.len().to_be_bytes());
            if let Ok(modified) = meta.modified()
                && let Ok(dur) = modified.duration_since(UNIX_EPOCH)
            {
                mix(&dur.as_secs().to_be_bytes());
                mix(&dur.subsec_nanos().to_be_bytes());
            }
        }
    }
    hash
}

fn build_cached_fmt(cache_dir: &Path, target_fmt: &Path) -> Result<PathBuf, String> {
    let exe = env::current_exe().map_err(|e| format!("cannot resolve current_exe: {e}"))?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let staging_dir = cache_dir.join(format!(".tmp-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&staging_dir)
        .map_err(|e| format!("cannot create staging dir {}: {e}", staging_dir.display()))?;

    let mut cmd = Command::new(&exe);
    cmd.current_dir(&staging_dir)
        .env(INTERNAL_FMT_BUILD_ENV, "1")
        .env_remove("HJFY_DOCX_OUT")
        .env_remove("HJFY_TRACE_PROSE_OUT")
        .env_remove("HJFY_DUMP_PROSE_OUT")
        .args([
            "-ini",
            "-interaction=nonstopmode",
            "-halt-on-error",
            "-jobname=pdflatex",
            "-progname=pdflatex",
            "-translate-file=cp227.tcx",
            "*pdflatex.ini",
        ]);

    let output = cmd.output();
    let result = match output {
        Ok(out) => {
            let built_fmt = staging_dir.join("pdflatex.fmt");
            if out.status.success() && built_fmt.is_file() {
                match inspect_fmt_file(&built_fmt) {
                    FmtCheck::Compatible => match fs::rename(&built_fmt, target_fmt) {
                        Ok(()) => Ok(target_fmt.to_path_buf()),
                        Err(rename_err) => {
                            // On Windows, `rename` fails if a concurrent process
                            // already moved a valid format into `target_fmt`.
                            if target_fmt.is_file()
                                && inspect_fmt_file(target_fmt) == FmtCheck::Compatible
                            {
                                Ok(target_fmt.to_path_buf())
                            } else {
                                Err(format!(
                                    "failed to install {}: {rename_err}",
                                    target_fmt.display()
                                ))
                            }
                        }
                    },
                    other => Err(format!("built format failed verification: {other:?}")),
                }
            } else {
                let tail = extract_log_tail(&staging_dir.join("pdflatex.log"), &out.stdout);
                Err(format!(
                    "initex exited with {} ({tail})",
                    out.status
                ))
            }
        }
        Err(err) => Err(format!("failed to spawn initex: {err}")),
    };

    let _ = fs::remove_dir_all(&staging_dir);
    result
}

fn extract_log_tail(log_path: &Path, stdout: &[u8]) -> String {
    let text = fs::read_to_string(log_path)
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| String::from_utf8_lossy(stdout).into_owned());
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let start = lines.len().saturating_sub(5);
    lines[start..].join(" | ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_raw_fmt_header(magic: u32, engine: &[u8], pool_checksum: u32, eqtb_size: u32) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(&magic.to_be_bytes());
        let padded_len = engine.len() + 4 - (engine.len() % 4);
        buf.extend_from_slice(&(padded_len as u32).to_be_bytes());
        buf.extend_from_slice(engine);
        buf.resize(8 + padded_len, 0);
        buf.extend_from_slice(&pool_checksum.to_be_bytes());
        // xord[256] + xchr[256] + xprn[256]
        buf.resize(buf.len() + 768, 0);
        buf.extend_from_slice(&FMT_MAX_HALFWORD.to_be_bytes());
        buf.extend_from_slice(&0u32.to_be_bytes()); // hash_high
        buf.extend_from_slice(&1u32.to_be_bytes()); // eTeXmode
        buf.extend_from_slice(&0u32.to_be_bytes()); // mem_bot
        buf.extend_from_slice(&3_000_000u32.to_be_bytes()); // mem_top
        buf.extend_from_slice(&eqtb_size.to_be_bytes());
        buf.extend_from_slice(&FMT_HASH_PRIME.to_be_bytes());
        buf.extend_from_slice(&FMT_HYPH_PRIME.to_be_bytes());
        buf
    }

    #[test]
    fn accepts_valid_pdftex_1_40_29_header() {
        let hdr = make_raw_fmt_header(FMT_MAGIC, FMT_ENGINE, FMT_POOL_CHECKSUM, FMT_EQTB_SIZE);
        assert_eq!(parse_fmt_header(&hdr), FmtCheck::Compatible);
    }

    #[test]
    fn rejects_mismatched_pool_checksum_like_older_texlive() {
        // Older pdfTeX (e.g. Debian/Ubuntu TL 2023 pdfTeX 1.40.25) has a different pool checksum.
        let hdr = make_raw_fmt_header(FMT_MAGIC, FMT_ENGINE, 123_456_789, FMT_EQTB_SIZE);
        match parse_fmt_header(&hdr) {
            FmtCheck::Incompatible(msg) => assert!(msg.contains("pool checksum"), "{msg}"),
            other => panic!("expected Incompatible, got {other:?}"),
        }
    }

    #[test]
    fn rejects_wrong_engine_and_eqtb_size() {
        let bad_eng = make_raw_fmt_header(FMT_MAGIC, b"xetex", FMT_POOL_CHECKSUM, FMT_EQTB_SIZE);
        assert!(matches!(parse_fmt_header(&bad_eng), FmtCheck::Incompatible(_)));

        let bad_eqtb = make_raw_fmt_header(FMT_MAGIC, FMT_ENGINE, FMT_POOL_CHECKSUM, 29_000);
        assert!(matches!(parse_fmt_header(&bad_eqtb), FmtCheck::Incompatible(_)));
    }

    #[test]
    fn inspects_uncompressed_fmt_file_on_disk() {
        let dir = env::temp_dir().join(format!("hjfy_fmt_hdr_unit_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let ok_path = dir.join("ok.fmt");
        fs::write(
            &ok_path,
            make_raw_fmt_header(FMT_MAGIC, FMT_ENGINE, FMT_POOL_CHECKSUM, FMT_EQTB_SIZE),
        )
        .unwrap();
        assert_eq!(inspect_fmt_file(&ok_path), FmtCheck::Compatible);

        let old_path = dir.join("old.fmt");
        fs::write(
            &old_path,
            make_raw_fmt_header(FMT_MAGIC, FMT_ENGINE, 999_999, FMT_EQTB_SIZE),
        )
        .unwrap();
        assert!(matches!(inspect_fmt_file(&old_path), FmtCheck::Incompatible(_)));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cache_key_changes_when_input_files_or_root_change() {
        let dir = env::temp_dir().join(format!("hjfy_fmt_key_unit_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let ini = dir.join("pdflatex.ini");
        fs::write(&ini, "v1").unwrap();

        let k1 = compute_cache_key("/usr/share/texlive", Some(&ini), None, None);
        let k2 = compute_cache_key("/usr/local/texlive/2026", Some(&ini), None, None);
        assert_ne!(k1, k2);

        fs::write(&ini, "v2_longer_content").unwrap();
        let k3 = compute_cache_key("/usr/share/texlive", Some(&ini), None, None);
        assert_ne!(k1, k3);

        let _ = fs::remove_dir_all(&dir);
    }
}
