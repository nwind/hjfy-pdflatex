//! Raw FFI entry points into the patched `pdfTeX 1.40.29` C engine and
//! bundled `zlib` / `kpathsea` probing helpers.

use std::ffi::{c_char, c_int, c_uchar, c_void};

// Ensure `hjfy_cjk_ffi` symbols are linked into the final binary.
pub use hjfy_cjk_ffi;

unsafe extern "C" {
    /// Entry point into `pdfTeX` (renamed from `main()` in `hjfy_pdftex_entry.c`).
    pub fn hjfy_pdftex_main(argc: c_int, argv: *mut *mut c_char) -> c_int;

    /// Inflates up to `out_cap` bytes from a gzip-compressed prefix into `out`.
    /// Returns bytes written or `-1` on error.
    pub fn hjfy_zlib_inflate_prefix(
        in_buf: *const c_uchar,
        in_len: usize,
        out_buf: *mut c_uchar,
        out_cap: usize,
    ) -> c_int;

    /// Opens an isolated `kpathsea` instance (does not touch global `kpse_def`).
    pub fn hjfy_kpse_open(argv0: *const c_char, progname: *const c_char) -> *mut c_void;

    /// Locates a format (`is_fmt != 0`) or TeX input (`is_fmt == 0`) file
    /// without invoking `mktexfmt` / `mktextex`.
    pub fn hjfy_kpse_find_file(
        handle: *mut c_void,
        name: *const c_char,
        is_fmt: c_int,
    ) -> *mut c_char;

    /// Expands a `kpathsea` variable such as `TEXMFROOT`.
    pub fn hjfy_kpse_var_value(handle: *mut c_void, var: *const c_char) -> *mut c_char;

    /// Closes an isolated `kpathsea` instance opened with `hjfy_kpse_open`.
    pub fn hjfy_kpse_close(handle: *mut c_void);

    /// Frees strings returned by `hjfy_kpse_find_file` / `hjfy_kpse_var_value`.
    pub fn hjfy_kpse_free_str(s: *mut c_char);
}
