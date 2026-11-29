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

#ifdef __cplusplus
}
#endif

#endif /* HJFY_CJK_H */
