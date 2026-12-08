#ifndef HJFY_CJK_H
#define HJFY_CJK_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef enum {
    HJFY_CJK_CLASS_NONE = 0,
    HJFY_CJK_CLASS_IDEOGRAPH = 1,
    HJFY_CJK_CLASS_KANA = 2,
    HJFY_CJK_CLASS_HANGUL = 3,
    HJFY_CJK_CLASS_OPEN_PUNCT = 4,
    HJFY_CJK_CLASS_CLOSE_PUNCT = 5,
    HJFY_CJK_CLASS_MIDDLE_PUNCT = 6,
    HJFY_CJK_CLASS_FULLWIDTH = 7
} HjfyCjkClass;

typedef struct {
    uint16_t face_id;
    uint32_t glyph_id;
    int32_t  width_sp;
    int32_t  height_sp;
    int32_t  depth_sp;
    uint8_t  cjk_class;
    uint8_t  fake_slant;
    uint8_t  found;
} HjfyShapedChar;

typedef struct {
    int32_t penalty;
    int32_t glue_width;
    int32_t glue_stretch;
    int32_t glue_shrink;
    uint8_t insert_penalty;
    uint8_t insert_glue;
} HjfyBreakGlue;

typedef struct {
    uint16_t face_id;
    uint8_t  is_cff;
    int32_t  ascent;
    int32_t  descent;
    int32_t  cap_height;
    int32_t  bbox[4];
    int32_t  italic_angle;
    int32_t  stem_v;
    uint32_t flags;
    const char *ps_name;
    size_t      ps_name_len;
    const uint8_t *font_stream;
    size_t         font_stream_len;
    const uint8_t *to_unicode_cmap;
    size_t         to_unicode_cmap_len;
    const uint8_t *w_array;
    size_t         w_array_len;
} HjfyPdfFontData;

/* Global lifecycle (also callable from Rust CLI before entering pdftex_main). */
int  hjfy_cjk_init_default(void);
void hjfy_cjk_reset_usage(void);

/* 1. Selective UTF-8 CJK interception. Returns 1 if CJK matched, 0 otherwise. */
int hjfy_cjk_decode_utf8(const uint8_t *buf, size_t len, uint32_t *out_cp, size_t *out_consumed);

/* 2. Shape a single CJK codepoint under current TeX font & NFSS state. Returns 1 on success. */
int hjfy_cjk_shape_char(
    uint32_t cp,
    int32_t font_size_sp,
    const char *nfss_family,
    const char *nfss_series,
    const char *nfss_shape,
    const char *tex_font_name,
    HjfyShapedChar *out
);

/* 3. Kinsoku line-breaking and CJK-Latin glue calculation. */
void hjfy_cjk_inter_glue(uint32_t prev_cp, uint32_t cur_cp, int32_t font_size_sp, HjfyBreakGlue *out);
void hjfy_cjk_latin_glue(uint32_t cjk_cp, int is_cjk_before_latin, int32_t font_size_sp, HjfyBreakGlue *out);

/* 4. PDF glyph tracking and subset export at finish_pdf_file.
 * Returns the compact subset GID (1..N, or 0 for .notdef) to emit in <GGGG> Tj. */
uint32_t hjfy_cjk_mark_glyph_used(uint16_t face_id, uint32_t glyph_id, uint32_t cp);
size_t hjfy_cjk_used_face_count(void);
int hjfy_cjk_export_pdf_font(size_t index, HjfyPdfFontData *out);
void hjfy_cjk_free_pdf_font(HjfyPdfFontData *data);

/* 5. PDF bookmark / metadata UTF-16BE encoding.
 * Returns 1 if encoded (caller must free with hjfy_cjk_free_bytes), 0 if unchanged. */
int hjfy_cjk_encode_pdf_string(const uint8_t *raw, size_t len, uint8_t **out_hex, size_t *out_len);
void hjfy_cjk_free_bytes(uint8_t *ptr, size_t len);

/* 6. Engine-assisted source-span prose tracing (zero overhead when disabled). */
typedef enum {
    HJFY_TRACE_MODE_TEXT = 0,
    HJFY_TRACE_MODE_MATH = 1
} HjfyTraceMode;

typedef enum {
    HJFY_TRACE_SINK_CSNAME = 1,
    HJFY_TRACE_SINK_PATH   = 2
} HjfyTraceSink;

int  hjfy_prose_trace_enabled(void);
void hjfy_prose_trace_record_file(const char *file_path, size_t file_path_len);
void hjfy_prose_trace_record_char(
    const char *file_path,
    size_t file_path_len,
    uint32_t line_no,
    uint32_t codepoint,
    uint8_t is_macro_expansion
);
void hjfy_prose_trace_record_char_v2(
    const char *file_path,
    size_t file_path_len,
    uint32_t line_no,
    uint32_t byte_col,
    uint32_t codepoint,
    uint8_t is_macro_expansion,
    uint8_t mode,
    uint8_t is_tt_font,
    const char *env_name,
    size_t env_name_len,
    const char *macro_chain,
    size_t macro_chain_len
);
void hjfy_prose_trace_record_sink(
    const char *file_path,
    size_t file_path_len,
    uint32_t line_no,
    uint32_t byte_col,
    uint8_t sink_kind,
    const char *macro_chain,
    size_t macro_chain_len
);
void hjfy_prose_trace_flush(void);

/* 7. Streaming plain-text prose dumper (zero overhead when disabled). */
typedef enum {
    HJFY_PROSE_BOUNDARY_SPACE = 1,
    HJFY_PROSE_BOUNDARY_MATH  = 2,
    HJFY_PROSE_BOUNDARY_PAR   = 3
} HjfyProseBoundary;

int  hjfy_prose_dump_enabled(void);
void hjfy_prose_dump_record_char(
    const char *file_path,
    size_t file_path_len,
    uint32_t line_no,
    uint32_t codepoint,
    uint8_t mode,
    uint8_t is_tt_font,
    const char *env_name,
    size_t env_name_len
);
void hjfy_prose_dump_record_boundary(uint8_t kind);
void hjfy_prose_dump_flush(void);

/* 8. Structured DOCX semantic IR capture (zero overhead when disabled). */
typedef enum {
    HJFY_DOCX_ANCHOR_PAR              = 1,
    HJFY_DOCX_ANCHOR_MATH             = 2,
    HJFY_DOCX_ANCHOR_TABLE_START      = 3,
    HJFY_DOCX_ANCHOR_TABLE_END        = 4,
    HJFY_DOCX_ANCHOR_FOOTNOTE         = 5,
    HJFY_DOCX_ANCHOR_IMAGE            = 6,
    HJFY_DOCX_ANCHOR_DISPLAY_MATH_END = 7
} HjfyDocxAnchorKind;

typedef enum {
    HJFY_MATH_OP_SYMBOL           = 1,
    HJFY_MATH_OP_TEXT             = 2,
    HJFY_MATH_OP_SUB_START        = 3,
    HJFY_MATH_OP_SUB_END          = 4,
    HJFY_MATH_OP_SUP_START        = 5,
    HJFY_MATH_OP_SUP_END          = 6,
    HJFY_MATH_OP_FRAC_START       = 7,
    HJFY_MATH_OP_FRAC_DEN         = 8,
    HJFY_MATH_OP_FRAC_DELIMS      = 9,
    HJFY_MATH_OP_FRAC_END         = 10,
    HJFY_MATH_OP_RADICAL_START    = 11,
    HJFY_MATH_OP_RADICAL_END      = 12,
    HJFY_MATH_OP_ACCENT_START     = 13,
    HJFY_MATH_OP_ACCENT_END       = 14,
    HJFY_MATH_OP_OVER_START       = 15,
    HJFY_MATH_OP_OVER_END         = 16,
    HJFY_MATH_OP_UNDER_START      = 17,
    HJFY_MATH_OP_UNDER_END        = 18,
    HJFY_MATH_OP_LEFT_DELIM       = 19,
    HJFY_MATH_OP_RIGHT_DELIM      = 20,
    HJFY_MATH_OP_GROUP_START      = 21,
    HJFY_MATH_OP_GROUP_END        = 22,
    HJFY_MATH_OP_OP_LIMITS        = 23,
    HJFY_MATH_OP_MATRIX_START     = 24,
    HJFY_MATH_OP_MATRIX_ROW_START = 25,
    HJFY_MATH_OP_MATRIX_CELL_START= 26,
    HJFY_MATH_OP_MATRIX_CELL_END  = 27,
    HJFY_MATH_OP_MATRIX_ROW_END   = 28,
    HJFY_MATH_OP_MATRIX_END       = 29,
    HJFY_MATH_OP_EQNO             = 30,
    HJFY_MATH_OP_TABLE_REF        = 31,
    HJFY_MATH_OP_MATH_REF         = 32,
    HJFY_MATH_OP_GROUPCHR_START   = 33,
    HJFY_MATH_OP_GROUPCHR_END     = 34,
    HJFY_MATH_OP_RADICAL_JOIN     = 35
} HjfyMathOpTag;

int      hjfy_docx_enabled(void);

uint32_t hjfy_docx_begin_par(
    const char *env_name,
    size_t env_len,
    const char *macro_chain,
    size_t chain_len,
    int32_t font_size_sp,
    uint8_t list_depth,
    uint8_t is_restricted_cell,
    uint8_t align
);
void     hjfy_docx_par_push_char(
    uint32_t par_id,
    uint32_t cp,
    uint8_t is_cjk,
    const char *tex_font_name,
    const char *nfss_fam,
    const char *nfss_ser,
    const char *nfss_shp,
    int32_t font_size_sp,
    int32_t vshift_sp
);
void     hjfy_docx_par_push_space(uint32_t par_id);
void     hjfy_docx_par_push_math_ref(uint32_t par_id, uint32_t math_id, uint8_t is_display, int32_t vshift_sp);
void     hjfy_docx_par_push_image_ref(uint32_t par_id, uint32_t image_id);
void     hjfy_docx_par_push_footnote_ref(uint32_t par_id, uint32_t footnote_id);
void     hjfy_docx_par_push_link_start(uint32_t par_id, const char *target, size_t target_len, uint8_t is_external);
void     hjfy_docx_par_push_link_end(uint32_t par_id);
void     hjfy_docx_par_push_dest(uint32_t par_id, const char *name, size_t name_len);
void     hjfy_docx_end_par(uint32_t par_id);

uint32_t hjfy_docx_math_begin(uint8_t is_display);
void     hjfy_docx_math_push_op(
    uint32_t math_id,
    uint8_t tag,
    uint32_t a,
    uint32_t b,
    const char *str_val,
    size_t str_len
);
void     hjfy_docx_math_end(uint32_t math_id);

uint32_t hjfy_docx_table_begin(const char *env_name, size_t env_len, uint8_t is_math_align);
void     hjfy_docx_table_rule(uint32_t tbl_id, int32_t height_sp);
void     hjfy_docx_table_row_begin(uint32_t tbl_id);
void     hjfy_docx_table_cell_begin(uint32_t tbl_id, uint16_t colspan, uint8_t align);
void     hjfy_docx_table_cell_add_block(uint32_t tbl_id, uint8_t anchor_kind, uint32_t handle_id);

uint32_t hjfy_docx_register_image(
    const char *path,
    size_t path_len,
    uint8_t img_type,
    int32_t page_num,
    int32_t width_sp,
    int32_t height_sp
);
uint32_t hjfy_docx_register_footnote(const uint32_t *par_ids, size_t count);
uint32_t hjfy_docx_register_vmode_footnote(const uint32_t *par_ids, size_t count);

void     hjfy_docx_shipout_commit_anchor(uint8_t anchor_kind, uint32_t handle_id);
void     hjfy_docx_shipout_push_dest(const char *name, size_t name_len);
void     hjfy_docx_set_two_column(uint8_t is_two_column);
void     hjfy_docx_notify_pdf_output(const char *path, size_t path_len);
void     hjfy_docx_finalize(void);

#ifdef __cplusplus
}
#endif

#endif /* HJFY_CJK_H */
