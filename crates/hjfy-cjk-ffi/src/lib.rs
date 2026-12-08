//! C ABI bridge exposing `hjfy-cjk-core` to patched `pdfTeX`.

use std::ffi::{CStr, c_char, c_int};
use std::ptr;
use std::slice;
use std::sync::OnceLock;

use hjfy_cjk_core::{CjkEngine, CjkFontConfig, ExportedPdfFont};

static ENGINE: OnceLock<CjkEngine> = OnceLock::new();

/// Initializes the global CJK engine with an explicit Rust configuration.
pub fn init_with_config(config: CjkFontConfig) -> Result<(), hjfy_cjk_core::FontError> {
    if ENGINE.get().is_some() {
        return Ok(());
    }
    let engine = CjkEngine::new(config)?;
    let _ = ENGINE.set(engine);
    Ok(())
}

fn engine() -> Option<&'static CjkEngine> {
    if let Some(e) = ENGINE.get() {
        return Some(e);
    }
    if let Ok(e) = CjkEngine::from_env_and_system() {
        let _ = ENGINE.set(e);
    }
    ENGINE.get()
}

#[repr(C)]
pub struct HjfyShapedChar {
    pub face_id: u16,
    pub glyph_id: u32,
    pub width_sp: i32,
    pub height_sp: i32,
    pub depth_sp: i32,
    pub cjk_class: u8,
    pub fake_slant: u8,
    pub found: u8,
}

#[repr(C)]
pub struct HjfyBreakGlue {
    pub penalty: i32,
    pub glue_width: i32,
    pub glue_stretch: i32,
    pub glue_shrink: i32,
    pub insert_penalty: u8,
    pub insert_glue: u8,
}

#[repr(C)]
pub struct HjfyPdfFontData {
    pub face_id: u16,
    pub is_cff: u8,
    pub ascent: i32,
    pub descent: i32,
    pub cap_height: i32,
    pub bbox: [i32; 4],
    pub italic_angle: i32,
    pub stem_v: i32,
    pub flags: u32,
    pub ps_name: *const c_char,
    pub ps_name_len: usize,
    pub font_stream: *const u8,
    pub font_stream_len: usize,
    pub to_unicode_cmap: *const u8,
    pub to_unicode_cmap_len: usize,
    pub w_array: *const u8,
    pub w_array_len: usize,
}

#[unsafe(no_mangle)]
pub extern "C" fn hjfy_cjk_init_default() -> c_int {
    if engine().is_some() { 1 } else { 0 }
}

#[unsafe(no_mangle)]
pub extern "C" fn hjfy_cjk_reset_usage() {
    if let Some(e) = ENGINE.get() {
        e.reset_usage();
    }
}

/// # Safety
/// `buf` must be valid for `len` bytes; `out_cp` and `out_consumed` must be valid writable pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hjfy_cjk_decode_utf8(
    buf: *const u8,
    len: usize,
    out_cp: *mut u32,
    out_consumed: *mut usize,
) -> c_int {
    if buf.is_null() || out_cp.is_null() || out_consumed.is_null() || len == 0 {
        return 0;
    }
    let bytes = unsafe { slice::from_raw_parts(buf, len) };
    if let Some((cp, consumed)) = hjfy_cjk_core::decode_cjk_utf8(bytes) {
        unsafe {
            *out_cp = cp;
            *out_consumed = consumed;
        }
        1
    } else {
        0
    }
}

/// # Safety
/// String pointers may be null or valid NUL-terminated C strings; `out` must be writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hjfy_cjk_shape_char(
    cp: u32,
    font_size_sp: i32,
    nfss_family: *const c_char,
    nfss_series: *const c_char,
    nfss_shape: *const c_char,
    tex_font_name: *const c_char,
    out: *mut HjfyShapedChar,
) -> c_int {
    if out.is_null() {
        return 0;
    }
    let Some(eng) = engine() else {
        return 0;
    };
    let fam = unsafe { c_str_or_empty(nfss_family) };
    let ser = unsafe { c_str_or_empty(nfss_series) };
    let shp = unsafe { c_str_or_empty(nfss_shape) };
    let tfn = unsafe { c_str_or_empty(tex_font_name) };

    let shaped = eng.shape_char(cp, font_size_sp, fam, ser, shp, tfn);
    unsafe {
        *out = HjfyShapedChar {
            face_id: shaped.face_id,
            glyph_id: shaped.glyph_id as u32,
            width_sp: shaped.width_sp,
            height_sp: shaped.height_sp,
            depth_sp: shaped.depth_sp,
            cjk_class: shaped.cjk_class as u8,
            fake_slant: u8::from(shaped.fake_slant),
            found: u8::from(shaped.found),
        };
    }
    1
}

/// # Safety
/// `out` must be a valid writable pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hjfy_cjk_inter_glue(
    prev_cp: u32,
    cur_cp: u32,
    font_size_sp: i32,
    out: *mut HjfyBreakGlue,
) {
    if out.is_null() {
        return;
    }
    let g = hjfy_cjk_core::inter_cjk_glue(prev_cp, cur_cp, font_size_sp);
    unsafe {
        *out = HjfyBreakGlue {
            penalty: g.penalty,
            glue_width: g.glue_width,
            glue_stretch: g.glue_stretch,
            glue_shrink: g.glue_shrink,
            insert_penalty: u8::from(g.insert_penalty),
            insert_glue: u8::from(g.insert_glue),
        };
    }
}

/// # Safety
/// `out` must be a valid writable pointer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hjfy_cjk_latin_glue(
    cjk_cp: u32,
    is_cjk_before_latin: c_int,
    font_size_sp: i32,
    out: *mut HjfyBreakGlue,
) {
    if out.is_null() {
        return;
    }
    let g = hjfy_cjk_core::cjk_latin_glue(cjk_cp, is_cjk_before_latin != 0, font_size_sp);
    unsafe {
        *out = HjfyBreakGlue {
            penalty: g.penalty,
            glue_width: g.glue_width,
            glue_stretch: g.glue_stretch,
            glue_shrink: g.glue_shrink,
            insert_penalty: u8::from(g.insert_penalty),
            insert_glue: u8::from(g.insert_glue),
        };
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn hjfy_cjk_mark_glyph_used(face_id: u16, glyph_id: u32, cp: u32) -> u32 {
    if let Some(eng) = engine()
        && let Ok(gid) = u16::try_from(glyph_id)
    {
        return eng.mark_glyph_used(face_id, gid, cp) as u32;
    }
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn hjfy_cjk_used_face_count() -> usize {
    engine().map(|e| e.used_face_ids().len()).unwrap_or(0)
}

/// # Safety
/// `out` must be a valid writable pointer. Caller must free with `hjfy_cjk_free_pdf_font`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hjfy_cjk_export_pdf_font(
    index: usize,
    out: *mut HjfyPdfFontData,
) -> c_int {
    if out.is_null() {
        return 0;
    }
    let Some(eng) = engine() else {
        return 0;
    };
    let ids = eng.used_face_ids();
    let Some(&face_id) = ids.get(index) else {
        return 0;
    };
    let Ok(exported) = eng.export_pdf_font(face_id) else {
        return 0;
    };
    unsafe {
        *out = into_ffi_pdf_font(exported);
    }
    1
}

/// # Safety
/// `data` must point to a struct previously populated by `hjfy_cjk_export_pdf_font`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hjfy_cjk_free_pdf_font(data: *mut HjfyPdfFontData) {
    if data.is_null() {
        return;
    }
    let d = unsafe { &mut *data };
    unsafe {
        free_boxed_bytes(d.ps_name as *mut u8, d.ps_name_len);
        free_boxed_bytes(d.font_stream as *mut u8, d.font_stream_len);
        free_boxed_bytes(d.to_unicode_cmap as *mut u8, d.to_unicode_cmap_len);
        free_boxed_bytes(d.w_array as *mut u8, d.w_array_len);
    }
    d.ps_name = ptr::null();
    d.font_stream = ptr::null();
    d.to_unicode_cmap = ptr::null();
    d.w_array = ptr::null();
}

/// # Safety
/// `raw` must be valid for `len` bytes; `out_hex` and `out_len` must be writable pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hjfy_cjk_encode_pdf_string(
    raw: *const u8,
    len: usize,
    out_hex: *mut *mut u8,
    out_len: *mut usize,
) -> c_int {
    if raw.is_null() || out_hex.is_null() || out_len.is_null() || len == 0 {
        return 0;
    }
    let bytes = unsafe { slice::from_raw_parts(raw, len) };
    let Some(encoded) = hjfy_cjk_core::encode_pdf_string_utf16be(bytes) else {
        return 0;
    };
    let (ptr, out_l) = leak_boxed_bytes(encoded);
    unsafe {
        *out_hex = ptr;
        *out_len = out_l;
    }
    1
}

/// # Safety
/// `ptr` and `len` must have been returned by `hjfy_cjk_encode_pdf_string`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hjfy_cjk_free_bytes(ptr: *mut u8, len: usize) {
    unsafe {
        free_boxed_bytes(ptr, len);
    }
}

fn into_ffi_pdf_font(f: ExportedPdfFont) -> HjfyPdfFontData {
    let (ps_ptr, ps_len) = leak_boxed_bytes(f.ps_name.into_bytes());
    let (fs_ptr, fs_len) = leak_boxed_bytes(f.font_stream);
    let (cm_ptr, cm_len) = leak_boxed_bytes(f.to_unicode_cmap);
    let (wa_ptr, wa_len) = leak_boxed_bytes(f.w_array);
    HjfyPdfFontData {
        face_id: f.face_id,
        is_cff: u8::from(f.is_cff),
        ascent: f.ascent,
        descent: f.descent,
        cap_height: f.cap_height,
        bbox: f.bbox,
        italic_angle: f.italic_angle,
        stem_v: f.stem_v,
        flags: f.flags,
        ps_name: ps_ptr as *const c_char,
        ps_name_len: ps_len,
        font_stream: fs_ptr,
        font_stream_len: fs_len,
        to_unicode_cmap: cm_ptr,
        to_unicode_cmap_len: cm_len,
        w_array: wa_ptr,
        w_array_len: wa_len,
    }
}

fn leak_boxed_bytes(v: Vec<u8>) -> (*mut u8, usize) {
    let boxed: Box<[u8]> = v.into_boxed_slice();
    let len = boxed.len();
    let ptr = Box::into_raw(boxed) as *mut u8;
    (ptr, len)
}

unsafe fn free_boxed_bytes(ptr: *mut u8, len: usize) {
    if !ptr.is_null() {
        let slice_ptr = ptr::slice_from_raw_parts_mut(ptr, len);
        let _ = unsafe { Box::from_raw(slice_ptr) };
    }
}

unsafe fn c_str_or_empty<'a>(ptr: *const c_char) -> &'a str {
    if ptr.is_null() {
        return "";
    }
    unsafe { CStr::from_ptr(ptr) }.to_str().unwrap_or("")
}

#[unsafe(no_mangle)]
pub extern "C" fn hjfy_prose_trace_enabled() -> c_int {
    if hjfy_cjk_core::prose_trace::is_prose_trace_enabled() {
        1
    } else {
        0
    }
}

/// # Safety
/// `file_path` must be valid for `file_path_len` bytes when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hjfy_prose_trace_record_file(
    file_path: *const c_char,
    file_path_len: usize,
) {
    if file_path.is_null() || file_path_len == 0 {
        return;
    }
    let bytes = unsafe { slice::from_raw_parts(file_path as *const u8, file_path_len) };
    if let Ok(path_str) = std::str::from_utf8(bytes) {
        hjfy_cjk_core::prose_trace::record_file_open(path_str);
    }
}

/// # Safety
/// `file_path` must be valid for `file_path_len` bytes when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hjfy_prose_trace_record_char(
    file_path: *const c_char,
    file_path_len: usize,
    line_no: u32,
    codepoint: u32,
    is_macro_expansion: u8,
) {
    if file_path.is_null() || file_path_len == 0 {
        return;
    }
    let bytes = unsafe { slice::from_raw_parts(file_path as *const u8, file_path_len) };
    if let Ok(path_str) = std::str::from_utf8(bytes) {
        hjfy_cjk_core::prose_trace::record_prose_char(
            path_str,
            line_no,
            codepoint,
            is_macro_expansion != 0,
        );
    }
}

/// # Safety
/// All non-null string pointers must be valid for their corresponding lengths.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn hjfy_prose_trace_record_char_v2(
    file_path: *const c_char,
    file_path_len: usize,
    line_no: u32,
    byte_col: u32,
    codepoint: u32,
    is_macro_expansion: u8,
    mode: u8,
    is_tt_font: u8,
    env_name: *const c_char,
    env_name_len: usize,
    macro_chain: *const c_char,
    macro_chain_len: usize,
) {
    if file_path.is_null() || file_path_len == 0 {
        return;
    }
    let path_bytes = unsafe { slice::from_raw_parts(file_path as *const u8, file_path_len) };
    let Ok(path_str) = std::str::from_utf8(path_bytes) else {
        return;
    };
    let env_str = if env_name.is_null() || env_name_len == 0 {
        ""
    } else {
        let b = unsafe { slice::from_raw_parts(env_name as *const u8, env_name_len) };
        std::str::from_utf8(b).unwrap_or("")
    };
    let chain_str = if macro_chain.is_null() || macro_chain_len == 0 {
        ""
    } else {
        let b = unsafe { slice::from_raw_parts(macro_chain as *const u8, macro_chain_len) };
        std::str::from_utf8(b).unwrap_or("")
    };
    hjfy_cjk_core::prose_trace::record_prose_char_v2(
        path_str,
        line_no,
        byte_col,
        codepoint,
        is_macro_expansion != 0,
        mode == 1,
        is_tt_font != 0,
        env_str,
        chain_str,
    );
}

/// # Safety
/// All non-null string pointers must be valid for their corresponding lengths.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hjfy_prose_trace_record_sink(
    file_path: *const c_char,
    file_path_len: usize,
    line_no: u32,
    byte_col: u32,
    sink_kind: u8,
    macro_chain: *const c_char,
    macro_chain_len: usize,
) {
    if file_path.is_null() || file_path_len == 0 {
        return;
    }
    let path_bytes = unsafe { slice::from_raw_parts(file_path as *const u8, file_path_len) };
    let Ok(path_str) = std::str::from_utf8(path_bytes) else {
        return;
    };
    let chain_str = if macro_chain.is_null() || macro_chain_len == 0 {
        ""
    } else {
        let b = unsafe { slice::from_raw_parts(macro_chain as *const u8, macro_chain_len) };
        std::str::from_utf8(b).unwrap_or("")
    };
    hjfy_cjk_core::prose_trace::record_sink(path_str, line_no, byte_col, sink_kind, chain_str);
}

#[unsafe(no_mangle)]
pub extern "C" fn hjfy_prose_trace_flush() {
    hjfy_cjk_core::prose_trace::flush_prose_trace();
}

#[unsafe(no_mangle)]
pub extern "C" fn hjfy_prose_dump_enabled() -> c_int {
    if hjfy_cjk_core::prose_dump::is_prose_dump_enabled() {
        1
    } else {
        0
    }
}

/// # Safety
/// All non-null string pointers must be valid for their corresponding lengths.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn hjfy_prose_dump_record_char(
    file_path: *const c_char,
    file_path_len: usize,
    line_no: u32,
    codepoint: u32,
    mode: u8,
    is_tt_font: u8,
    env_name: *const c_char,
    env_name_len: usize,
) {
    if file_path.is_null() || file_path_len == 0 {
        return;
    }
    let path_bytes = unsafe { slice::from_raw_parts(file_path as *const u8, file_path_len) };
    let Ok(path_str) = std::str::from_utf8(path_bytes) else {
        return;
    };
    let env_str = if env_name.is_null() || env_name_len == 0 {
        ""
    } else {
        let b = unsafe { slice::from_raw_parts(env_name as *const u8, env_name_len) };
        std::str::from_utf8(b).unwrap_or("")
    };
    hjfy_cjk_core::prose_dump::record_dump_char(
        path_str,
        line_no,
        codepoint,
        mode == 1,
        is_tt_font != 0,
        env_str,
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn hjfy_prose_dump_record_boundary(kind: u8) {
    hjfy_cjk_core::prose_dump::record_dump_boundary(kind);
}

#[unsafe(no_mangle)]
pub extern "C" fn hjfy_prose_dump_flush() {
    hjfy_cjk_core::prose_dump::flush_prose_dump();
}

// ---------------------------------------------------------------------------
// 8. Structured DOCX semantic IR capture FFI
// ---------------------------------------------------------------------------

unsafe fn slice_str_or_empty<'a>(ptr: *const c_char, len: usize) -> &'a str {
    if ptr.is_null() || len == 0 {
        return "";
    }
    let bytes = unsafe { slice::from_raw_parts(ptr as *const u8, len) };
    std::str::from_utf8(bytes).unwrap_or("")
}

#[unsafe(no_mangle)]
pub extern "C" fn hjfy_docx_enabled() -> c_int {
    if hjfy_docx::is_docx_enabled() { 1 } else { 0 }
}

/// # Safety
/// Non-null string pointers must be valid for their corresponding lengths.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn hjfy_docx_begin_par(
    env_name: *const c_char,
    env_len: usize,
    macro_chain: *const c_char,
    chain_len: usize,
    font_size_sp: i32,
    list_depth: u8,
    is_restricted_cell: u8,
    align: u8,
) -> u32 {
    let env = unsafe { slice_str_or_empty(env_name, env_len) };
    let chain = unsafe { slice_str_or_empty(macro_chain, chain_len) };
    hjfy_docx::collector::begin_par(
        env,
        chain,
        font_size_sp,
        list_depth,
        is_restricted_cell != 0,
        align,
    )
}

/// # Safety
/// String pointers may be null or valid NUL-terminated C strings.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn hjfy_docx_par_push_char(
    par_id: u32,
    cp: u32,
    is_cjk: u8,
    tex_font_name: *const c_char,
    nfss_fam: *const c_char,
    nfss_ser: *const c_char,
    nfss_shp: *const c_char,
    font_size_sp: i32,
    vshift_sp: i32,
) {
    let tfn = unsafe { c_str_or_empty(tex_font_name) };
    let fam = unsafe { c_str_or_empty(nfss_fam) };
    let ser = unsafe { c_str_or_empty(nfss_ser) };
    let shp = unsafe { c_str_or_empty(nfss_shp) };
    hjfy_docx::collector::par_push_char(
        par_id,
        cp,
        is_cjk != 0,
        tfn,
        fam,
        ser,
        shp,
        font_size_sp,
        vshift_sp,
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn hjfy_docx_par_push_space(par_id: u32) {
    hjfy_docx::collector::par_push_space(par_id);
}

#[unsafe(no_mangle)]
pub extern "C" fn hjfy_docx_par_push_math_ref(
    par_id: u32,
    math_id: u32,
    is_display: u8,
    vshift_sp: i32,
) {
    hjfy_docx::collector::par_push_math_ref(par_id, math_id, is_display != 0, vshift_sp);
}

#[unsafe(no_mangle)]
pub extern "C" fn hjfy_docx_par_push_image_ref(par_id: u32, image_id: u32) {
    hjfy_docx::collector::par_push_image_ref(par_id, image_id);
}

#[unsafe(no_mangle)]
pub extern "C" fn hjfy_docx_par_push_footnote_ref(par_id: u32, footnote_id: u32) {
    hjfy_docx::collector::par_push_footnote_ref(par_id, footnote_id);
}

/// # Safety
/// `target` must be valid for `target_len` bytes when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hjfy_docx_par_push_link_start(
    par_id: u32,
    target: *const c_char,
    target_len: usize,
    is_external: u8,
) {
    let t = unsafe { slice_str_or_empty(target, target_len) };
    hjfy_docx::collector::par_push_link_start(par_id, t, is_external != 0);
}

#[unsafe(no_mangle)]
pub extern "C" fn hjfy_docx_par_push_link_end(par_id: u32) {
    hjfy_docx::collector::par_push_link_end(par_id);
}

/// # Safety
/// `name` must be valid for `name_len` bytes when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hjfy_docx_par_push_dest(
    par_id: u32,
    name: *const c_char,
    name_len: usize,
) {
    let n = unsafe { slice_str_or_empty(name, name_len) };
    hjfy_docx::collector::par_push_dest(par_id, n);
}

#[unsafe(no_mangle)]
pub extern "C" fn hjfy_docx_end_par(par_id: u32) {
    hjfy_docx::collector::end_par(par_id);
}

#[unsafe(no_mangle)]
pub extern "C" fn hjfy_docx_math_begin(is_display: u8) -> u32 {
    hjfy_docx::collector::math_begin(is_display != 0)
}

/// # Safety
/// `str_val` must be valid for `str_len` bytes when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hjfy_docx_math_push_op(
    math_id: u32,
    tag: u8,
    a: u32,
    b: u32,
    str_val: *const c_char,
    str_len: usize,
) {
    let s = unsafe { slice_str_or_empty(str_val, str_len) };
    hjfy_docx::collector::math_push_op(math_id, tag, a, b, s);
}

#[unsafe(no_mangle)]
pub extern "C" fn hjfy_docx_math_end(math_id: u32) {
    hjfy_docx::collector::math_end(math_id);
}

/// # Safety
/// `env_name` must be valid for `env_len` bytes when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hjfy_docx_table_begin(
    env_name: *const c_char,
    env_len: usize,
    is_math_align: u8,
) -> u32 {
    let env = unsafe { slice_str_or_empty(env_name, env_len) };
    hjfy_docx::collector::table_begin(env, is_math_align != 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn hjfy_docx_table_rule(tbl_id: u32, height_sp: i32) {
    hjfy_docx::collector::table_rule(tbl_id, height_sp);
}

#[unsafe(no_mangle)]
pub extern "C" fn hjfy_docx_table_row_begin(tbl_id: u32) {
    hjfy_docx::collector::table_row_begin(tbl_id);
}

#[unsafe(no_mangle)]
pub extern "C" fn hjfy_docx_table_cell_begin(tbl_id: u32, colspan: u16, align: u8) {
    hjfy_docx::collector::table_cell_begin(tbl_id, colspan, align);
}

#[unsafe(no_mangle)]
pub extern "C" fn hjfy_docx_table_cell_add_block(tbl_id: u32, anchor_kind: u8, handle_id: u32) {
    hjfy_docx::collector::table_cell_add_block(tbl_id, anchor_kind, handle_id);
}

/// # Safety
/// `path` must be valid for `path_len` bytes when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hjfy_docx_register_image(
    path: *const c_char,
    path_len: usize,
    img_type: u8,
    page_num: i32,
    width_sp: i32,
    height_sp: i32,
) -> u32 {
    let p = unsafe { slice_str_or_empty(path, path_len) };
    hjfy_docx::collector::register_image(p, img_type, page_num, width_sp, height_sp)
}

/// # Safety
/// `par_ids` must be valid for `count` `u32` elements when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hjfy_docx_register_footnote(par_ids: *const u32, count: usize) -> u32 {
    if par_ids.is_null() || count == 0 {
        return 0;
    }
    let slice = unsafe { slice::from_raw_parts(par_ids, count) };
    hjfy_docx::collector::register_footnote(slice.to_vec())
}

/// # Safety
/// `par_ids` must be valid for `count` `u32` elements when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hjfy_docx_register_vmode_footnote(
    par_ids: *const u32,
    count: usize,
) -> u32 {
    if par_ids.is_null() || count == 0 {
        return 0;
    }
    let slice = unsafe { slice::from_raw_parts(par_ids, count) };
    hjfy_docx::collector::register_vmode_footnote(slice.to_vec())
}

#[unsafe(no_mangle)]
pub extern "C" fn hjfy_docx_shipout_commit_anchor(anchor_kind: u8, handle_id: u32) {
    hjfy_docx::collector::shipout_commit_anchor(anchor_kind, handle_id);
}

/// # Safety
/// `name` must be valid for `name_len` bytes when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hjfy_docx_shipout_push_dest(name: *const c_char, name_len: usize) {
    let n = unsafe { slice_str_or_empty(name, name_len) };
    hjfy_docx::collector::shipout_push_dest(n);
}

#[unsafe(no_mangle)]
pub extern "C" fn hjfy_docx_set_two_column(is_two_column: u8) {
    hjfy_docx::collector::set_two_column(is_two_column != 0);
}

/// # Safety
/// `path` must be valid for `path_len` bytes when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn hjfy_docx_notify_pdf_output(path: *const c_char, path_len: usize) {
    let p = unsafe { slice_str_or_empty(path, path_len) };
    hjfy_docx::collector::notify_pdf_output_path(p);
}

#[unsafe(no_mangle)]
pub extern "C" fn hjfy_docx_finalize() {
    if let Err(err) = hjfy_docx::finalize_docx() {
        eprintln!("[hjfy-pdflatex] error: failed to write docx: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffi_decode_and_bookmark_roundtrip() {
        let s = "中文测试";
        let mut cp = 0u32;
        let mut consumed = 0usize;
        let ok = unsafe {
            hjfy_cjk_decode_utf8(s.as_ptr(), s.len(), &mut cp, &mut consumed)
        };
        assert_eq!(ok, 1);
        assert_eq!(cp, '中' as u32);
        assert_eq!(consumed, 3);

        let mut hex_ptr = ptr::null_mut();
        let mut hex_len = 0usize;
        let enc_ok = unsafe {
            hjfy_cjk_encode_pdf_string(s.as_ptr(), s.len(), &mut hex_ptr, &mut hex_len)
        };
        assert_eq!(enc_ok, 1);
        let hex_slice = unsafe { slice::from_raw_parts(hex_ptr, hex_len) };
        assert!(hex_slice.starts_with(b"<FEFF"));
        unsafe { hjfy_cjk_free_bytes(hex_ptr, hex_len) };
    }
}
