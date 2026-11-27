//! Raw FFI entry point into the patched `pdfTeX 1.40.29` C engine.

use std::ffi::{c_char, c_int};

// Ensure `hjfy_cjk_ffi` symbols are linked into the final binary.
pub use hjfy_cjk_ffi;

unsafe extern "C" {
    /// Entry point into `pdfTeX` (renamed from `main()` in `hjfy_pdftex_entry.c`).
    pub fn hjfy_pdftex_main(argc: c_int, argv: *mut *mut c_char) -> c_int;
}
