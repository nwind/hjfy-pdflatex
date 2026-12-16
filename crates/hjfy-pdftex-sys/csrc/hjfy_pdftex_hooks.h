#ifndef HJFY_PDFTEX_HOOKS_H
#define HJFY_PDFTEX_HOOKS_H

#ifdef HJFY_CJK

#include <stdio.h>
#include <string.h>
#include "hjfy_cjk.h"

/* Bit 30 marks an intercepted CJK Unicode scalar token in a 32-bit halfword.
 * Does not collide with char tokens (0..4094) or CS tokens (4095..~500000),
 * preserving 100% binary compatibility with stock TeX Live pdflatex.fmt.
 */
#define HJFY_CJK_TOKEN_FLAG     0x40000000L
#define HJFY_CJK_CP_MASK        0x001FFFFFL
#define HJFY_IS_CJK_TOKEN(t)    (((t) & HJFY_CJK_TOKEN_FLAG) != 0)
#define HJFY_CJK_TOKEN_CP(t)    ((uint32_t)((t) & HJFY_CJK_CP_MASK))
#define HJFY_MAKE_CJK_TOKEN(cp) ((halfword)(HJFY_CJK_TOKEN_FLAG | ((cp) & HJFY_CJK_CP_MASK)))

/* Dedicated whatsit_node (type=8) subtype for CJK characters.
 * Word layout matches pdf_refximage_node (14) for words 1..3:
 *   word 0: type=8 (whatsit), subtype=60, link
 *   word 1: width  (scaled)
 *   word 2: height (scaled)
 *   word 3: depth  (scaled)
 *   word 4: LH = unicode_cp (u32), RH = (face_id << 17) | (fake_slant << 16) | (gid & 0xFFFF)
 *   word 5: scaled_size (scaled)
 */
#define HJFY_CJK_WHATSIT_SUBTYPE 60
#define HJFY_CJK_NODE_SIZE       6

#define HJFY_NODE_IS_CJK(p) \
    ((p) != -268435455L && (p) < himemmin && zmem[(p)].hh.b0 == 8 && zmem[(p)].hh.b1 == HJFY_CJK_WHATSIT_SUBTYPE)

#define HJFY_NODE_CP(p)          ((uint32_t)zmem[(p) + 4].hh.v.LH)
#define HJFY_NODE_FACE_ID(p)     ((uint16_t)((((uint32_t)zmem[(p) + 4].hh.v.RH) >> 17) & 0xFFu))
#define HJFY_NODE_FAKE_SLANT(p)  ((uint8_t)((((uint32_t)zmem[(p) + 4].hh.v.RH) >> 16) & 1u))
#define HJFY_NODE_CJK_BOLD(p)    ((uint8_t)((((uint32_t)zmem[(p) + 4].hh.v.RH) >> 25) & 1u))
#define HJFY_NODE_CJK_ITALIC(p)  ((uint8_t)((((uint32_t)zmem[(p) + 4].hh.v.RH) >> 26) & 1u))
#define HJFY_NODE_CJK_MONO(p)    ((uint8_t)((((uint32_t)zmem[(p) + 4].hh.v.RH) >> 27) & 1u))
#define HJFY_NODE_GID(p)         ((uint32_t)(((uint32_t)zmem[(p) + 4].hh.v.RH) & 0xFFFFu))
#define HJFY_NODE_SCALED_SIZE(p) (zmem[(p) + 5].cint)

#define HJFY_MAX_CJK_FACES 256

/* Shared across pdftex0.c and pdftexini.c (instantiated in hjfy_pdftex_entry.c). */
EXTERN integer hjfy_cjk_face_objnum[HJFY_MAX_CJK_FACES];
EXTERN unsigned char hjfy_cjk_face_used_on_page[HJFY_MAX_CJK_FACES];
EXTERN unsigned char hjfy_cjk_any_used_on_page;

/* Print a Unicode scalar as UTF-8 bytes via pdfTeX's printchar() (used by \write, .aux, .toc, .log). */
static inline void hjfy_print_utf8_cp(uint32_t cp) {
    if (cp < 0x80) {
        printchar((ASCIIcode)cp);
    } else if (cp < 0x800) {
        printchar((ASCIIcode)(0xC0 | (cp >> 6)));
        printchar((ASCIIcode)(0x80 | (cp & 0x3F)));
    } else if (cp < 0x10000) {
        printchar((ASCIIcode)(0xE0 | (cp >> 12)));
        printchar((ASCIIcode)(0x80 | ((cp >> 6) & 0x3F)));
        printchar((ASCIIcode)(0x80 | (cp & 0x3F)));
    } else if (cp <= 0x10FFFF) {
        printchar((ASCIIcode)(0xF0 | (cp >> 18)));
        printchar((ASCIIcode)(0x80 | ((cp >> 12) & 0x3F)));
        printchar((ASCIIcode)(0x80 | ((cp >> 6) & 0x3F)));
        printchar((ASCIIcode)(0x80 | (cp & 0x3F)));
    }
}

/* Raw byte emitter into pdfTeX's PDF output buffer. */
static inline void hjfy_pdf_put_byte(uint8_t b) {
    if (pdfosmode && (1 + pdfptr > pdfbufsize)) {
        pdfosgetosbuf(1);
    } else if (!pdfosmode && (1 + pdfptr > pdfbufsize)) {
        pdfflush();
    }
    pdfbuf[pdfptr] = b;
    incr(pdfptr);
}

static inline void hjfy_pdf_put_bytes(const uint8_t *data, size_t len) {
    for (size_t i = 0; i < len; ++i) {
        hjfy_pdf_put_byte(data[i]);
    }
}

static inline void hjfy_pdf_put_str(const char *s) {
    hjfy_pdf_put_bytes((const uint8_t *)s, strlen(s));
}

/* Read-only lookup of a zero-arg NFSS macro (e.g. f@family, f@series, f@shape) into buf. */
static inline void hjfy_read_nfss_macro(const char *name, char *out, size_t out_cap) {
    out[0] = '\0';
    size_t nlen = strlen(name);
    if (nlen == 0 || (size_t)(bufsize - last) < nlen + 4) {
        return;
    }
    boolean saved_no_new = nonewcontrolsequence;
    nonewcontrolsequence = true;
    integer start = last + 1;
    if (start + (integer)nlen >= bufsize) {
        nonewcontrolsequence = saved_no_new;
        return;
    }
    for (size_t i = 0; i < nlen; ++i) {
        buffer[start + (integer)i] = (ASCIIcode)(unsigned char)name[i];
    }
    halfword cs = idlookup(start, (integer)nlen);
    nonewcontrolsequence = saved_no_new;
    if (cs == 0 || cs == 15524) {
        return;
    }
    quarterword cmd = zeqtb[cs].hh.b0;
    if (cmd < 111 || cmd > 114) {
        return;
    }
    halfword tok_list = zeqtb[cs].hh.v.RH;
    if (tok_list == -268435455L) {
        return;
    }
    halfword p = zmem[tok_list].hh.v.RH; /* skip reference count */
    size_t pos = 0;
    while (p != -268435455L && pos + 1 < out_cap) {
        halfword t = zmem[p].hh.v.LH;
        if (t > 0 && t < 4095) {
            integer ch = t % 256;
            if (ch >= 32 && ch < 127) {
                out[pos++] = (char)ch;
            }
        }
        p = zmem[p].hh.v.RH;
    }
    out[pos] = '\0';
}

static inline void hjfy_read_tex_font_name(internalfontnumber f, char *out, size_t out_cap) {
    out[0] = '\0';
    if (f <= 0) return;
    strnumber s = fontname[f];
    poolpointer a = strstart[s];
    poolpointer b = strstart[s + 1];
    size_t pos = 0;
    while (a < b && pos + 1 < out_cap) {
        out[pos++] = (char)strpool[a++];
    }
    out[pos] = '\0';
}

/* Helper to append a penalty and/or glue node from HjfyBreakGlue to curlist.tailfield. */
static inline void hjfy_append_break_glue(const HjfyBreakGlue *g) {
    if (g->insert_penalty) {
        halfword pen = newpenalty(g->penalty);
        zmem[curlist.tailfield].hh.v.RH = pen;
        curlist.tailfield = pen;
    }
    if (g->insert_glue) {
        halfword spec = newspec(0);
        zmem[spec + 1].cint = g->glue_width;
        zmem[spec + 2].cint = g->glue_stretch;
        zmem[spec + 3].cint = g->glue_shrink;
        zmem[spec].hh.b0 = 0;
        zmem[spec].hh.b1 = 0;
        halfword gn = newglue(spec);
        zmem[curlist.tailfield].hh.v.RH = gn;
        curlist.tailfield = gn;
    }
}

/* Construct a single cjk_char_node for `cp` under current font & NFSS style. */
static inline halfword hjfy_make_cjk_node(uint32_t cp, scaled *out_fsize) {
    internalfontnumber f = zeqtb[27689].hh.v.RH;
    scaled fsize = (f > 0) ? fontsize[f] : (10 * 65536);
    if (out_fsize) *out_fsize = fsize;

    char nfss_fam[32], nfss_ser[32], nfss_shp[32], tfn[64];
    hjfy_read_nfss_macro("f@family", nfss_fam, sizeof(nfss_fam));
    hjfy_read_nfss_macro("f@series", nfss_ser, sizeof(nfss_ser));
    hjfy_read_nfss_macro("f@shape", nfss_shp, sizeof(nfss_shp));
    hjfy_read_tex_font_name(f, tfn, sizeof(tfn));

    HjfyShapedChar shaped;
    memset(&shaped, 0, sizeof(shaped));
    if (!hjfy_cjk_shape_char(cp, fsize, nfss_fam, nfss_ser, nfss_shp, tfn, &shaped)) {
        return -268435455L;
    }

    uint32_t style_bits = 0;
    if (strstr(nfss_ser, "b") != NULL || strstr(nfss_ser, "B") != NULL
        || strstr(tfn, "bx") != NULL || strstr(tfn, "bf") != NULL) {
        style_bits |= (1u << 25);
    }
    if (strcmp(nfss_shp, "it") == 0 || strcmp(nfss_shp, "sl") == 0 || shaped.fake_slant) {
        style_bits |= (1u << 26);
    }
    if (strstr(nfss_fam, "tt") != NULL || strstr(nfss_fam, "TT") != NULL
        || strstr(nfss_fam, "mono") != NULL || strstr(tfn, "tt") != NULL) {
        style_bits |= (1u << 27);
    }

    halfword p = getnode(HJFY_CJK_NODE_SIZE);
    zmem[p].hh.b0 = 8; /* whatsit_node */
    zmem[p].hh.b1 = HJFY_CJK_WHATSIT_SUBTYPE;
    zmem[p].hh.v.RH = -268435455L;
    zmem[p + 1].cint = shaped.width_sp;
    zmem[p + 2].cint = shaped.height_sp;
    zmem[p + 3].cint = shaped.depth_sp;
    zmem[p + 4].hh.v.LH = (halfword)cp;
    zmem[p + 4].hh.v.RH = (halfword)(
        style_bits |
        (((uint32_t)(shaped.face_id & 0xFFu)) << 17) |
        (((uint32_t)(shaped.fake_slant & 1u)) << 16) |
        (shaped.glyph_id & 0xFFFFu)
    );
    zmem[p + 5].cint = (scaled)((int64_t)fsize * 92 / 100);
    return p;
}

/* Only insert automatic CJK-Latin glue adjacent to ASCII alphanumerics (not punctuation/dashes/quotes). */
static inline int hjfy_is_latin_alnum(uint32_t ch) {
    return (ch >= '0' && ch <= '9')
        || (ch >= 'A' && ch <= 'Z')
        || (ch >= 'a' && ch <= 'z');
}

/* Append a CJK character node to curlist in horizontal mode (called from maincontrol lab70). */
static inline void hjfy_append_cjk_char(uint32_t cp) {
    scaled fsize = 10 * 65536;
    halfword p = hjfy_make_cjk_node(cp, &fsize);
    if (p == -268435455L) {
        return;
    }

    halfword tail = curlist.tailfield;
    if (HJFY_NODE_IS_CJK(tail)) {
        HjfyBreakGlue bg;
        hjfy_cjk_inter_glue(HJFY_NODE_CP(tail), cp, fsize, &bg);
        hjfy_append_break_glue(&bg);
    } else if (tail != curlist.headfield &&
               ((tail >= himemmin && hjfy_is_latin_alnum((uint32_t)zmem[tail].hh.b1))
                || (zmem[tail].hh.b0 == 9 /* math_node */))) {
        HjfyBreakGlue bg;
        hjfy_cjk_latin_glue(cp, 0, fsize, &bg);
        hjfy_append_break_glue(&bg);
    }

    zmem[curlist.tailfield].hh.v.RH = p;
    curlist.tailfield = p;
    curlist.auxfield.hh.v.LH = 1000; /* spacefactor = 1000 */
}

/* Append a bare CJK character in math mode as an ord_noad wrapping an hbox. */
static inline void hjfy_append_cjk_math(uint32_t cp) {
    halfword cjk = hjfy_make_cjk_node(cp, NULL);
    if (cjk == -268435455L) {
        return;
    }
    halfword box = hpack(cjk, 0, 1); /* additional 0pt */
    halfword noad = newnoad();
    zmem[noad + 1].hh.v.RH = 2; /* sub_box (1=math_char, 2=sub_box, 3=sub_mlist) */
    zmem[noad + 1].hh.v.LH = box;
    zmem[curlist.tailfield].hh.v.RH = noad;
    curlist.tailfield = noad;
}

/* Called right before a Latin char is appended in lab70: if tail is CJK, insert CJK->Latin glue. */
static inline void hjfy_maybe_insert_cjk_to_latin_glue(uint32_t next_ch) {
    halfword tail = curlist.tailfield;
    if (HJFY_NODE_IS_CJK(tail) && hjfy_is_latin_alnum(next_ch)) {
        internalfontnumber f = zeqtb[27689].hh.v.RH;
        scaled fsize = (f > 0) ? fontsize[f] : (10 * 65536);
        HjfyBreakGlue bg;
        hjfy_cjk_latin_glue(HJFY_NODE_CP(tail), 1, fsize, &bg);
        hjfy_append_break_glue(&bg);
    }
}

/* Emit a single CJK character glyph in pdfhlistout(). */
static inline void hjfy_pdf_out_cjk_char(halfword p, scaled cur_h, scaled base_line) {
    uint16_t face_id = HJFY_NODE_FACE_ID(p);
    uint32_t gid = HJFY_NODE_GID(p);
    uint32_t cp = HJFY_NODE_CP(p);
    uint8_t fake_slant = HJFY_NODE_FAKE_SLANT(p);
    scaled fsize = HJFY_NODE_SCALED_SIZE(p);

    if (face_id >= HJFY_MAX_CJK_FACES) {
        return;
    }
    if (hjfy_cjk_face_objnum[face_id] == 0) {
        hjfy_cjk_face_objnum[face_id] = pdfnewobjnum();
    }
    hjfy_cjk_face_used_on_page[face_id] = 1;
    hjfy_cjk_any_used_on_page = 1;
    uint32_t subset_gid = hjfy_cjk_mark_glyph_used(face_id, gid, cp);

    pdfendtext();
    pdfsetorigin(0, curpageheight);

    char buf[128];
    hjfy_pdf_put_str("BT\n/HJFYF");
    snprintf(buf, sizeof(buf), "%u ", (unsigned)face_id);
    hjfy_pdf_put_str(buf);
    pdfprintbp(fsize);
    hjfy_pdf_put_str(" Tf\n");

    if (fake_slant) {
        hjfy_pdf_put_str("1 0 0.167 1 ");
    } else {
        hjfy_pdf_put_str("1 0 0 1 ");
    }
    pdfprintbp(cur_h - pdforiginh);
    hjfy_pdf_put_byte(' ');
    pdfprintbp(pdforiginv - base_line);
    snprintf(buf, sizeof(buf), " Tm\n<%04X> Tj\nET\n", (unsigned)(subset_gid & 0xFFFFu));
    hjfy_pdf_put_str(buf);
}

/* Emit /HJFYF<id> <obj> 0 R entries inside page /Resources /Font << ... >>. */
static inline void hjfy_pdf_write_page_cjk_font_resources(void) {
    char buf[64];
    for (uint16_t id = 0; id < HJFY_MAX_CJK_FACES; ++id) {
        if (hjfy_cjk_face_used_on_page[id] && hjfy_cjk_face_objnum[id] > 0) {
            snprintf(buf, sizeof(buf), "/HJFYF%u %ld 0 R ",
                     (unsigned)id, (long)hjfy_cjk_face_objnum[id]);
            hjfy_pdf_put_str(buf);
        }
    }
}

/* Write all used CJK CID Type0 font objects at PDF finalization (after writefontstuff()). */
static inline void hjfy_write_all_cjk_pdf_fonts(void) {
    size_t count = hjfy_cjk_used_face_count();
    char buf[256];

    for (size_t i = 0; i < count; ++i) {
        HjfyPdfFontData fd;
        memset(&fd, 0, sizeof(fd));
        if (!hjfy_cjk_export_pdf_font(i, &fd)) {
            continue;
        }
        if (fd.face_id >= HJFY_MAX_CJK_FACES || hjfy_cjk_face_objnum[fd.face_id] <= 0) {
            hjfy_cjk_free_pdf_font(&fd);
            continue;
        }

        integer type0_obj = hjfy_cjk_face_objnum[fd.face_id];
        integer font_stream_obj = pdfnewobjnum();
        integer tounicode_obj = pdfnewobjnum();
        integer desc_obj = pdfnewobjnum();
        integer cidfont_obj = pdfnewobjnum();

        /* 1. Embedded FontFile2 (TrueType) or FontFile3 (CIDFontType0C for CFF OTF). */
        pdfbegindict(font_stream_obj, 0);
        if (fd.is_cff) {
            hjfy_pdf_put_str("/Subtype /CIDFontType0C\n");
        } else {
            snprintf(buf, sizeof(buf), "/Length1 %zu\n", fd.font_stream_len);
            hjfy_pdf_put_str(buf);
        }
        pdfbeginstream();
        hjfy_pdf_put_bytes(fd.font_stream, fd.font_stream_len);
        pdfendstream();
        pdfendobj();

        /* 2. /ToUnicode CMap stream. */
        pdfbegindict(tounicode_obj, 0);
        pdfbeginstream();
        hjfy_pdf_put_bytes(fd.to_unicode_cmap, fd.to_unicode_cmap_len);
        pdfendstream();
        pdfendobj();

        /* 3. /FontDescriptor dictionary. */
        pdfbegindict(desc_obj, 1);
        hjfy_pdf_put_str("/Type /FontDescriptor\n/FontName /");
        hjfy_pdf_put_bytes((const uint8_t *)fd.ps_name, fd.ps_name_len);
        snprintf(
            buf,
            sizeof(buf),
            "\n/Flags %u\n/FontBBox [%d %d %d %d]\n/ItalicAngle %d\n"
            "/Ascent %d\n/Descent %d\n/CapHeight %d\n/StemV %d\n",
            (unsigned)fd.flags,
            (int)fd.bbox[0], (int)fd.bbox[1], (int)fd.bbox[2], (int)fd.bbox[3],
            (int)fd.italic_angle, (int)fd.ascent, (int)fd.descent,
            (int)fd.cap_height, (int)fd.stem_v
        );
        hjfy_pdf_put_str(buf);
        if (fd.is_cff) {
            snprintf(buf, sizeof(buf), "/FontFile3 %ld 0 R\n", (long)font_stream_obj);
        } else {
            snprintf(buf, sizeof(buf), "/FontFile2 %ld 0 R\n", (long)font_stream_obj);
        }
        hjfy_pdf_put_str(buf);
        pdfenddict();

        /* 4. Descendant /CIDFont dictionary. */
        pdfbegindict(cidfont_obj, 1);
        hjfy_pdf_put_str(fd.is_cff
            ? "/Type /Font\n/Subtype /CIDFontType0\n/BaseFont /"
            : "/Type /Font\n/Subtype /CIDFontType2\n/BaseFont /");
        hjfy_pdf_put_bytes((const uint8_t *)fd.ps_name, fd.ps_name_len);
        snprintf(
            buf,
            sizeof(buf),
            "\n/CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >>\n"
            "/FontDescriptor %ld 0 R\n/DW 1000\n/W ",
            (long)desc_obj
        );
        hjfy_pdf_put_str(buf);
        hjfy_pdf_put_bytes(fd.w_array, fd.w_array_len);
        if (!fd.is_cff) {
            hjfy_pdf_put_str("\n/CIDToGIDMap /Identity\n");
        } else {
            hjfy_pdf_put_byte('\n');
        }
        pdfenddict();

        /* 5. Top-level /Type0 font dictionary (using reserved type0_obj). */
        pdfbegindict(type0_obj, 1);
        hjfy_pdf_put_str("/Type /Font\n/Subtype /Type0\n/BaseFont /");
        hjfy_pdf_put_bytes((const uint8_t *)fd.ps_name, fd.ps_name_len);
        snprintf(
            buf,
            sizeof(buf),
            "\n/Encoding /Identity-H\n/DescendantFonts [%ld 0 R]\n/ToUnicode %ld 0 R\n",
            (long)cidfont_obj, (long)tounicode_obj
        );
        hjfy_pdf_put_str(buf);
        pdfenddict();

        hjfy_cjk_free_pdf_font(&fd);
    }
}

/* Engine-assisted source-span prose tracing v2 (zero overhead when disabled). */
static inline uint32_t hjfy_trace_frame_col(const instaterecord *fr) {
    integer s = fr->startfield;
    integer l = fr->locfield;
    integer lim = fr->limitfield;
    if (l <= s) {
        return 0;
    }
    integer diff = l - s - 1;
    integer maxc = (lim >= s) ? (lim - s) : diff;
    if (diff > maxc) {
        diff = maxc;
    }
    return (diff > 0) ? (uint32_t)diff : 0;
}

static inline void hjfy_trace_resolve_frame(
    const char **out_path,
    size_t *out_len,
    uint32_t *out_line,
    uint32_t *out_col,
    integer *out_file_stack_idx
) {
    integer level = inopen;
    while (level > 0 && fullsourcefilenamestack[level] == 0) {
        level--;
    }
    if (level <= 0) {
        *out_path = NULL;
        *out_len = 0;
        *out_line = 0;
        if (out_col) *out_col = 0;
        if (out_file_stack_idx) *out_file_stack_idx = -1;
        return;
    }
    strnumber fn = fullsourcefilenamestack[level];
    poolpointer a = strstart[fn];
    poolpointer b = strstart[fn + 1];
    *out_path = (const char *)&strpool[a];
    *out_len = (b > a) ? (size_t)(b - a) : 0;
    *out_line = (uint32_t)((level == inopen) ? line : linestack[level + 1]);

    uint32_t col = 0;
    integer file_idx = -1;
    if (curinput.statefield != 0) {
        col = hjfy_trace_frame_col(&curinput);
        file_idx = inputptr;
    } else {
        for (integer k = inputptr - 1; k >= 0; --k) {
            if (inputstack[k].statefield != 0) {
                col = hjfy_trace_frame_col(&inputstack[k]);
                file_idx = k;
                break;
            }
        }
    }
    if (out_col) *out_col = col;
    if (out_file_stack_idx) *out_file_stack_idx = file_idx;
}

static inline int hjfy_trace_append_macro_cs(halfword cs, char *buf, size_t *pos, size_t cap) {
    if (cs < 514 || cs > eqtbtop || (cs >= 26627 && cs <= 30192) || (cs >= 15526 && cs < 17626)) {
        return 0;
    }
    strnumber s = hash[cs].v.RH;
    if (s <= 0 || s >= strptr) {
        return 0;
    }
    poolpointer a = strstart[s];
    poolpointer b = strstart[s + 1];
    if (b <= a) {
        return 0;
    }
    size_t nlen = (size_t)(b - a);
    if (nlen == 0 || nlen > 56) {
        return 0;
    }
    /* Normalize LaTeX3/xparse worker csnames (`\foo code`) and LaTeX2e
     * `\DeclareRobustCommand` worker csnames (`\foo `) back to `foo`. */
    if (nlen > 5
        && strpool[a + (poolpointer)(nlen - 5)] == ' '
        && strpool[a + (poolpointer)(nlen - 4)] == 'c'
        && strpool[a + (poolpointer)(nlen - 3)] == 'o'
        && strpool[a + (poolpointer)(nlen - 2)] == 'd'
        && strpool[a + (poolpointer)(nlen - 1)] == 'e') {
        nlen -= 5;
    } else if (nlen > 1 && strpool[a + (poolpointer)(nlen - 1)] == ' ') {
        nlen -= 1;
    }
    if (nlen == 0 || nlen > 48) {
        return 0;
    }
    for (size_t i = 0; i < nlen; ++i) {
        unsigned char c = (unsigned char)strpool[a + (poolpointer)i];
        int is_alpha = (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z');
        if (!is_alpha && !(c == '*' && i + 1 == nlen)) {
            return 0;
        }
    }
    size_t need = (*pos > 0 ? 1 : 0) + nlen;
    if (*pos + need >= cap) {
        return 0;
    }
    if (*pos > 0) {
        buf[(*pos)++] = '|';
    }
    for (size_t i = 0; i < nlen; ++i) {
        buf[(*pos)++] = (char)strpool[a + (poolpointer)i];
    }
    buf[*pos] = '\0';
    return 1;
}

static inline size_t hjfy_trace_collect_macro_chain(integer file_idx, char *buf, size_t cap) {
    buf[0] = '\0';
    if (file_idx < 0 || curinput.statefield != 0) {
        return 0;
    }
    size_t pos = 0;
    int added = 0;
    for (integer k = file_idx + 1; k < inputptr && added < 8; ++k) {
        if (inputstack[k].statefield == 0 && inputstack[k].indexfield == 5) {
            if (hjfy_trace_append_macro_cs(inputstack[k].namefield, buf, &pos, cap)) {
                added++;
            }
        }
    }
    if (added < 8 && curinput.statefield == 0 && curinput.indexfield == 5) {
        hjfy_trace_append_macro_cs(curinput.namefield, buf, &pos, cap);
    }
    return pos;
}

static inline int hjfy_trace_is_tt_family(const char *fam) {
    if (!fam || fam[0] == '\0') return 0;
    return strstr(fam, "tt") != NULL
        || strstr(fam, "TT") != NULL
        || strstr(fam, "mono") != NULL
        || strstr(fam, "Mono") != NULL
        || strstr(fam, "pcr") != NULL
        || strstr(fam, "cmtl") != NULL;
}

static inline void hjfy_trace_file_open(void) {
    if (!hjfy_prose_trace_enabled()) {
        return;
    }
    const char *path = NULL;
    size_t len = 0;
    uint32_t line_no = 0;
    hjfy_trace_resolve_frame(&path, &len, &line_no, NULL, NULL);
    if (path != NULL && len > 0) {
        hjfy_prose_trace_record_file(path, len);
    }
}

static inline void hjfy_trace_prose_char(uint32_t cp) {
    int trace_on = hjfy_prose_trace_enabled();
    int dump_on = hjfy_prose_dump_enabled();
    if (!trace_on && !dump_on) {
        return;
    }
    const char *path = NULL;
    size_t len = 0;
    uint32_t line_no = 0;
    uint32_t byte_col = 0;
    integer file_idx = -1;
    hjfy_trace_resolve_frame(&path, &len, &line_no, &byte_col, &file_idx);
    if (path == NULL || len == 0 || path[0] == '/') {
        return;
    }
    int abs_mode = curlist.modefield < 0 ? -curlist.modefield : curlist.modefield;
    uint8_t mode = (abs_mode == 209) ? (uint8_t)HJFY_TRACE_MODE_MATH : (uint8_t)HJFY_TRACE_MODE_TEXT;

    char env_name[64];
    hjfy_read_nfss_macro("@currenvir", env_name, sizeof(env_name));
    char nfss_fam[32];
    hjfy_read_nfss_macro("f@family", nfss_fam, sizeof(nfss_fam));
    uint8_t is_tt = (uint8_t)hjfy_trace_is_tt_family(nfss_fam);
    size_t env_len = strlen(env_name);

    if (trace_on) {
        uint8_t is_macro = (curinput.statefield == 0) ? 1 : 0;
        char macro_chain[256];
        size_t chain_len = hjfy_trace_collect_macro_chain(file_idx, macro_chain, sizeof(macro_chain));

        hjfy_prose_trace_record_char_v2(
            path,
            len,
            line_no,
            byte_col,
            cp,
            is_macro,
            mode,
            is_tt,
            env_name,
            env_len,
            macro_chain,
            chain_len
        );
    }
    if (dump_on) {
        hjfy_prose_dump_record_char(
            path,
            len,
            line_no,
            cp,
            mode,
            is_tt,
            env_name,
            env_len
        );
    }
}

static inline void hjfy_dump_boundary(uint8_t kind) {
    if (!hjfy_prose_dump_enabled()) {
        return;
    }
    hjfy_prose_dump_record_boundary(kind);
}

static inline void hjfy_trace_sink(uint8_t sink_kind) {
    if (!hjfy_prose_trace_enabled()) {
        return;
    }
    const char *path = NULL;
    size_t len = 0;
    uint32_t line_no = 0;
    uint32_t byte_col = 0;
    integer file_idx = -1;
    hjfy_trace_resolve_frame(&path, &len, &line_no, &byte_col, &file_idx);
    if (path == NULL || len == 0 || path[0] == '/') {
        return;
    }
    char macro_chain[256];
    size_t chain_len = hjfy_trace_collect_macro_chain(file_idx, macro_chain, sizeof(macro_chain));
    hjfy_prose_trace_record_sink(
        path,
        len,
        line_no,
        byte_col,
        sink_kind,
        macro_chain,
        chain_len
    );
}

/* ============================================================================
 * 8. Structured DOCX semantic IR capture (zero overhead when disabled).
 * ========================================================================== */

/* Dedicated zero-width whatsit_node (type=8) subtype for DOCX IR anchors.
 *   word 0: type=8 (whatsit), subtype=61, link
 *   word 1: cint = (integer)handle_id
 *   word 2: cint = (integer)anchor_kind
 */
#define HJFY_DOCX_ANCHOR_SUBTYPE 61
#define HJFY_DOCX_ANCHOR_SIZE    3

#define HJFY_NODE_IS_DOCX_ANCHOR(p) \
    ((p) != -268435455L && (p) < himemmin && zmem[(p)].hh.b0 == 8 && zmem[(p)].hh.b1 == HJFY_DOCX_ANCHOR_SUBTYPE)
#define HJFY_DOCX_ANCHOR_HANDLE(p) ((uint32_t)zmem[(p) + 1].cint)
#define HJFY_DOCX_ANCHOR_KIND(p)   ((uint8_t)zmem[(p) + 2].cint)

#define HJFY_MAX_SCANNED_IMAGES 512

typedef struct {
    integer objnum;
    uint8_t img_type;
    int32_t page_num;
    uint32_t docx_img_id;
    char path[512];
} HjfyScannedImageEntry;

EXTERN HjfyScannedImageEntry hjfy_docx_images[HJFY_MAX_SCANNED_IMAGES];
EXTERN size_t hjfy_docx_image_count;

typedef struct {
    integer xform_objnum;
    integer img_objnum;
} HjfyXformImageEntry;

EXTERN HjfyXformImageEntry hjfy_docx_xforms[HJFY_MAX_SCANNED_IMAGES];
EXTERN size_t hjfy_docx_xform_count;

static inline integer hjfy_docx_resolve_xform_image(integer xform_objnum) {
    for (size_t i = hjfy_docx_xform_count; i > 0; --i) {
        if (hjfy_docx_xforms[i - 1].xform_objnum == xform_objnum) {
            return hjfy_docx_xforms[i - 1].img_objnum;
        }
    }
    return 0;
}

static inline integer hjfy_docx_find_image_in_box(halfword p, int depth) {
    if (depth > 16) return 0;
    while (p != -268435455L) {
        if (p < himemmin) {
            quarterword t = zmem[p].hh.b0;
            if (t == 8) {
                quarterword sub = zmem[p].hh.b1;
                if (sub == 14) { /* pdf_refximage_node */
                    return zmem[p + 4].hh.v.LH;
                } else if (sub == 12) { /* nested pdf_refxform_node */
                    integer resolved = hjfy_docx_resolve_xform_image(zmem[p + 4].hh.v.LH);
                    if (resolved != 0) return resolved;
                }
            } else if (t == 0 || t == 1) {
                integer found = hjfy_docx_find_image_in_box(zmem[p + 5].hh.v.RH, depth + 1);
                if (found != 0) return found;
            }
        }
        p = zmem[p].hh.v.RH;
    }
    return 0;
}

/* Record mapping from \pdfxform objnum -> inner \pdfrefximage objnum (used by graphicx clip/trim/viewport). */
static inline void hjfy_docx_record_xform(integer xform_objnum, halfword box) {
    if (!hjfy_docx_enabled() || box == -268435455L || box >= himemmin) return;
    if (hjfy_docx_xform_count >= HJFY_MAX_SCANNED_IMAGES) return;
    integer img_objnum = hjfy_docx_find_image_in_box(box, 0);
    if (img_objnum != 0) {
        HjfyXformImageEntry *ent = &hjfy_docx_xforms[hjfy_docx_xform_count++];
        ent->xform_objnum = xform_objnum;
        ent->img_objnum = img_objnum;
    }
}

static inline halfword hjfy_docx_make_anchor_node(uint8_t kind, uint32_t handle_id) {
    halfword p = getnode(HJFY_DOCX_ANCHOR_SIZE);
    zmem[p].hh.b0 = 8; /* whatsit_node */
    zmem[p].hh.b1 = HJFY_DOCX_ANCHOR_SUBTYPE;
    zmem[p].hh.v.RH = -268435455L;
    zmem[p + 1].cint = (integer)handle_id;
    zmem[p + 2].cint = (integer)kind;
    return p;
}

static inline void hjfy_docx_prepend_anchor(halfword list_head_holder, uint8_t kind, uint32_t handle_id) {
    if (handle_id == 0) return;
    halfword anchor = hjfy_docx_make_anchor_node(kind, handle_id);
    zmem[anchor].hh.v.RH = zmem[list_head_holder].hh.v.RH;
    zmem[list_head_holder].hh.v.RH = anchor;
}

static inline void hjfy_docx_append_anchor_to_list(halfword list_head_holder, uint8_t kind, uint32_t handle_id) {
    if (handle_id == 0) return;
    halfword anchor = hjfy_docx_make_anchor_node(kind, handle_id);
    halfword p = list_head_holder;
    while (zmem[p].hh.v.RH != -268435455L) {
        p = zmem[p].hh.v.RH;
    }
    zmem[p].hh.v.RH = anchor;
}

/* Return the last non-DOCX-anchor node in the list headed by `head` (or `head` if
 * empty/anchors-only). Keeps zero-width DOCX anchor whatsits transparent to TeX's
 * \lastbox, \lastpenalty, \lastkern, \lastskip, \lastnodetype, \unpenalty, \unkern,
 * \unskip, and page-break adjacency checks (e.g. amsmath \measure@). */
static inline halfword hjfy_docx_effective_tail(halfword head, halfword tail) {
    if (tail == head || tail >= himemmin || !HJFY_NODE_IS_DOCX_ANCHOR(tail)) {
        return tail;
    }
    halfword last_real = head;
    halfword p = zmem[head].hh.v.RH;
    while (p != -268435455L) {
        if (!HJFY_NODE_IS_DOCX_ANCHOR(p)) {
            last_real = p;
        }
        p = zmem[p].hh.v.RH;
    }
    return last_real;
}

/* Skip any consecutive leading DOCX anchor nodes starting at `p`. */
static inline halfword hjfy_docx_skip_anchors(halfword p) {
    while (HJFY_NODE_IS_DOCX_ANCHOR(p)) {
        p = zmem[p].hh.v.RH;
    }
    return p;
}

/* Record scanned image path & page in scanimage() before flushstr(s). */
static inline void hjfy_docx_record_scanned_image(integer objnum, strnumber s, integer page_num, integer img_idx) {
    if (!hjfy_docx_enabled() || hjfy_docx_image_count >= HJFY_MAX_SCANNED_IMAGES) {
        return;
    }
    poolpointer a = strstart[s];
    poolpointer b = strstart[s + 1];
    size_t len = (b > a) ? (size_t)(b - a) : 0;
    if (len == 0) return;
    HjfyScannedImageEntry *ent = &hjfy_docx_images[hjfy_docx_image_count++];
    ent->objnum = objnum;
    ent->page_num = (int32_t)(page_num > 0 ? page_num : 1);
    ent->docx_img_id = 0;
    if (ispdfimage(img_idx)) {
        ent->img_type = 1;
    } else if (ispngimage(img_idx)) {
        ent->img_type = 2;
    } else {
        ent->img_type = 3; /* JPG or auto-detected by magic bytes in Rust */
    }
    if (len >= sizeof(ent->path)) len = sizeof(ent->path) - 1;
    for (size_t i = 0; i < len; ++i) {
        ent->path[i] = (char)strpool[a + (poolpointer)i];
    }
    ent->path[len] = '\0';
}

static inline HjfyScannedImageEntry *hjfy_docx_find_scanned_image(integer objnum) {
    for (size_t i = hjfy_docx_image_count; i > 0; --i) {
        if (hjfy_docx_images[i - 1].objnum == objnum) {
            return &hjfy_docx_images[i - 1];
        }
    }
    return NULL;
}

static inline uint32_t hjfy_docx_get_or_register_image(integer objnum, scaled w, scaled h) {
    HjfyScannedImageEntry *ent = hjfy_docx_find_scanned_image(objnum);
    if (ent == NULL) return 0;
    if (ent->docx_img_id != 0) return ent->docx_img_id;
    ent->docx_img_id = hjfy_docx_register_image(
        ent->path,
        strlen(ent->path),
        ent->img_type,
        ent->page_num,
        w,
        h
    );
    return ent->docx_img_id;
}

/* Read token list bytes (used for pdf_start_link URI / pdf_dest name). */
static inline size_t hjfy_docx_read_token_list(halfword tok_list, char *out, size_t cap) {
    out[0] = '\0';
    if (tok_list == -268435455L || cap < 2) return 0;
    halfword p = zmem[tok_list].hh.v.RH; /* skip refcount */
    size_t pos = 0;
    while (p != -268435455L && pos + 1 < cap) {
        halfword t = zmem[p].hh.v.LH;
        if (t > 0 && t < 4095) {
            unsigned char ch = (unsigned char)(t % 256);
            if (ch >= 32 && ch < 127) {
                out[pos++] = (char)ch;
            }
        }
        p = zmem[p].hh.v.RH;
    }
    out[pos] = '\0';
    return pos;
}

/* Collect semantic macro names on inputstack (including @-kernel macros like @sect, @maketitle). */
static inline int hjfy_docx_append_sem_cs(halfword cs, char *buf, size_t *pos, size_t cap) {
    if (cs < 514 || cs > eqtbtop || (cs >= 26627 && cs <= 30192) || (cs >= 15526 && cs < 17626)) {
        return 0;
    }
    strnumber s = hash[cs].v.RH;
    if (s <= 0 || s >= strptr) return 0;
    poolpointer a = strstart[s];
    poolpointer b = strstart[s + 1];
    if (b <= a) return 0;
    size_t nlen = (size_t)(b - a);
    if (nlen == 0 || nlen > 48) return 0;
    if (nlen > 5 && strpool[a + (poolpointer)(nlen - 5)] == ' '
        && strpool[a + (poolpointer)(nlen - 4)] == 'c'
        && strpool[a + (poolpointer)(nlen - 3)] == 'o'
        && strpool[a + (poolpointer)(nlen - 2)] == 'd'
        && strpool[a + (poolpointer)(nlen - 1)] == 'e') {
        nlen -= 5;
    } else if (nlen > 1 && strpool[a + (poolpointer)(nlen - 1)] == ' ') {
        nlen -= 1;
    }
    if (nlen == 0 || nlen > 40) return 0;
    for (size_t i = 0; i < nlen; ++i) {
        unsigned char c = (unsigned char)strpool[a + (poolpointer)i];
        int ok = (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || c == '@' || (c == '*' && i + 1 == nlen);
        if (!ok) return 0;
    }
    size_t need = (*pos > 0 ? 1 : 0) + nlen;
    if (*pos + need >= cap) return 0;
    if (*pos > 0) buf[(*pos)++] = '|';
    for (size_t i = 0; i < nlen; ++i) {
        buf[(*pos)++] = (char)strpool[a + (poolpointer)i];
    }
    buf[*pos] = '\0';
    return 1;
}

static inline size_t hjfy_docx_collect_semantic_macros(char *buf, size_t cap) {
    buf[0] = '\0';
    size_t pos = 0;
    int added = 0;
    for (integer k = inputptr - 1; k >= 0 && added < 16; --k) {
        if (inputstack[k].statefield == 0 && inputstack[k].indexfield == 5) {
            if (hjfy_docx_append_sem_cs(inputstack[k].namefield, buf, &pos, cap)) {
                added++;
            }
        }
    }
    if (added < 16 && curinput.statefield == 0 && curinput.indexfield == 5) {
        hjfy_docx_append_sem_cs(curinput.namefield, buf, &pos, cap);
    }
    return pos;
}

static inline uint8_t hjfy_docx_read_list_depth(void) {
    boolean saved_no_new = nonewcontrolsequence;
    nonewcontrolsequence = true;
    const char *name = "@listdepth";
    size_t nlen = 10;
    integer start = last + 1;
    uint8_t depth = 0;
    if (start + (integer)nlen < bufsize) {
        for (size_t i = 0; i < nlen; ++i) {
            buffer[start + (integer)i] = (ASCIIcode)(unsigned char)name[i];
        }
        halfword cs = idlookup(start, (integer)nlen);
        if (cs != 0 && cs != 15524) {
            quarterword cmd = zeqtb[cs].hh.b0;
            if (cmd == 89) { /* char_given / countdef_token? Actually countdef is assign_int (73) */
                integer val = zeqtb[cs].hh.v.RH;
                if (val >= 0 && val <= 6) depth = (uint8_t)val;
            } else if (cmd == 73) {
                integer val = zeqtb[zeqtb[cs].hh.v.RH].cint;
                if (val >= 0 && val <= 6) depth = (uint8_t)val;
            }
        }
    }
    nonewcontrolsequence = saved_no_new;
    return depth;
}

/* Extract UTF-8 plain text from a box (used for \text{...}, CJK math sub_box, and \eqno). */
static inline void hjfy_docx_append_utf8_buf(uint32_t cp, char *buf, size_t *pos, size_t cap) {
    if (cp < 0x80) {
        if (*pos + 1 < cap) buf[(*pos)++] = (char)cp;
    } else if (cp < 0x800) {
        if (*pos + 2 < cap) {
            buf[(*pos)++] = (char)(0xC0 | (cp >> 6));
            buf[(*pos)++] = (char)(0x80 | (cp & 0x3F));
        }
    } else if (cp < 0x10000) {
        if (*pos + 3 < cap) {
            buf[(*pos)++] = (char)(0xE0 | (cp >> 12));
            buf[(*pos)++] = (char)(0x80 | ((cp >> 6) & 0x3F));
            buf[(*pos)++] = (char)(0x80 | (cp & 0x3F));
        }
    } else if (cp <= 0x10FFFF) {
        if (*pos + 4 < cap) {
            buf[(*pos)++] = (char)(0xF0 | (cp >> 18));
            buf[(*pos)++] = (char)(0x80 | ((cp >> 12) & 0x3F));
            buf[(*pos)++] = (char)(0x80 | ((cp >> 6) & 0x3F));
            buf[(*pos)++] = (char)(0x80 | (cp & 0x3F));
        }
    }
    buf[*pos] = '\0';
}

/* Decode OMX (cmex/lmex/txex) or mathx extensible delimiter glyph slots inside \bigl/\Bigl boxes. */
static inline uint32_t hjfy_docx_decode_omx_delim(const char *tfn, uint32_t ch) {
    if (strstr(tfn, "mathx") != NULL) {
        if (ch <= 0x06) return '(';
        if (ch == 0x07) return '|';
        if (ch >= 0x08 && ch <= 0x0E) return ')';
        if (ch == 0x0F) return 0x2016; /* ‖ */
        if (ch >= 0x10 && ch <= 0x16) return '[';
        if (ch >= 0x18 && ch <= 0x1F) return ']';
        if (ch >= 0x20 && ch <= 0x27) return '{';
        if (ch >= 0x28 && ch <= 0x2F) return '}';
        if (ch >= 0x40 && ch <= 0x43) return 0x27E8; /* ⟨ */
        if (ch >= 0x44 && ch <= 0x47) return 0x27E9; /* ⟩ */
        if (ch >= 0x50 && ch <= 0x53) return 0x2308; /* ⌈ */
        if (ch >= 0x54 && ch <= 0x57) return 0x2309; /* ⌉ */
        if (ch >= 0x58 && ch <= 0x5B) return 0x230A; /* ⌊ */
        if (ch >= 0x5C && ch <= 0x5F) return 0x230B; /* ⌋ */
        return 0;
    }
    if (strstr(tfn, "MnSymbolE") != NULL || strstr(tfn, "mnsymbole") != NULL) {
        if (ch <= 0x04) return '[';
        if (ch >= 0x05 && ch <= 0x09) return ']';
        if (ch >= 0x0A && ch <= 0x0E) return 0x230A; /* ⌊ */
        if (ch >= 0x0F && ch <= 0x13) return 0x230B; /* ⌋ */
        if (ch >= 0x14 && ch <= 0x18) return 0x2308; /* ⌈ */
        if (ch >= 0x19 && ch <= 0x1D) return 0x2309; /* ⌉ */
        if (ch >= 0x52 && ch <= 0x57) return '|';
        if (ch >= 0x58 && ch <= 0x5D) return 0x2016; /* ‖ */
        if (ch >= 0x60 && ch <= 0x64) return 0x27E8; /* ⟨ */
        if (ch >= 0x65 && ch <= 0x69) return 0x27E9; /* ⟩ */
        if (ch >= 0x7E && ch <= 0x82) return '/';
        if (ch >= 0x83 && ch <= 0x87) return 0x2216; /* ∖ */
        if (ch >= 0x88 && ch <= 0x8C) return '(';
        if (ch >= 0x8D && ch <= 0x91) return ')';
        if (ch >= 0x98 && ch <= 0x9C) return '{';
        if (ch >= 0x9D && ch <= 0xA1) return '}';
        return 0;
    }
    switch (ch) {
    case 0x00: case 0x10: case 0x12: case 0x20: case 0x30: return '(';
    case 0x01: case 0x11: case 0x13: case 0x21: case 0x31: return ')';
    case 0x02: case 0x14: case 0x22: case 0x32: return '[';
    case 0x03: case 0x15: case 0x23: case 0x33: return ']';
    case 0x04: case 0x16: case 0x24: case 0x34: return 0x230A; /* ⌊ */
    case 0x05: case 0x17: case 0x25: case 0x35: return 0x230B; /* ⌋ */
    case 0x06: case 0x18: case 0x26: case 0x36: return 0x2308; /* ⌈ */
    case 0x07: case 0x19: case 0x27: case 0x37: return 0x2309; /* ⌉ */
    case 0x08: case 0x1A: case 0x28: case 0x38: case 0x6E: return '{';
    case 0x09: case 0x1B: case 0x29: case 0x39: case 0x6F: return '}';
    case 0x0A: case 0x1C: case 0x2A: case 0x3A: return 0x27E8; /* ⟨ */
    case 0x0B: case 0x1D: case 0x2B: case 0x3B: return 0x27E9; /* ⟩ */
    case 0x0C: case 0x3C: return '|';
    case 0x0D: case 0x3D: return 0x2016; /* ‖ */
    case 0x0E: case 0x1E: case 0x2C: return '/';
    case 0x0F: case 0x1F: case 0x2D: return 0x2216; /* ∖ */
    default: return 0;
    }
}

static inline int hjfy_docx_is_omx_font(const char *tfn) {
    if (!tfn || tfn[0] == '\0') return 0;
    return strstr(tfn, "cmex") != NULL
        || strstr(tfn, "lmex") != NULL
        || strstr(tfn, "txex") != NULL
        || strstr(tfn, "pxex") != NULL
        || strstr(tfn, "ntxex") != NULL
        || strstr(tfn, "mathex") != NULL
        || strstr(tfn, "mathx") != NULL
        || strstr(tfn, "7v") != NULL
        || strstr(tfn, "fourier-mex") != NULL
        || strstr(tfn, "MnSymbolE") != NULL
        || strstr(tfn, "mnsymbole") != NULL;
}

/* Detect TeX `\upbracefill` (1 -> \underbrace, starts with 0x7C '|') or
 * `\downbracefill` (2 -> \overbrace, starts with 0x7A 'z') inside an OMX hlist/vbox. */
static inline int hjfy_docx_box_bracefill_kind(halfword p, int depth) {
    if (depth > 16) return 0;
    while (p != -268435455L) {
        if (p >= himemmin) {
            internalfontnumber f = (internalfontnumber)zmem[p].hh.b0;
            uint32_t ch = (uint32_t)zmem[p].hh.b1;
            if (ch >= 0x7A && ch <= 0x7D) {
                char tfn[64];
                hjfy_read_tex_font_name(f, tfn, sizeof(tfn));
                if (hjfy_docx_is_omx_font(tfn)) {
                    return (ch == 0x7A) ? 2 : 1;
                }
            }
        } else {
            quarterword t = zmem[p].hh.b0;
            if (t == 0 || t == 1 || t == 13) {
                int k = hjfy_docx_box_bracefill_kind(zmem[p + 5].hh.v.RH, depth + 1);
                if (k != 0) return k;
            }
        }
        p = zmem[p].hh.v.RH;
    }
    return 0;
}

static inline int hjfy_docx_is_ts1_font(const char *tfn) {
    if (!tfn || tfn[0] == '\0') return 0;
    char low[64];
    size_t len = 0;
    while (tfn[len] && len + 1 < sizeof(low)) {
        char c = tfn[len];
        low[len++] = (c >= 'A' && c <= 'Z') ? (char)(c + 32) : c;
    }
    low[len] = '\0';
    if (len >= 2 && low[0] == 't' && low[1] == 'c') return 1;
    if (strstr(low, "-ts1") != NULL || strstr(low, "ts1-") != NULL) return 1;
    if (len >= 2 && low[len - 1] == 'c' && (low[len - 2] == '8' || low[len - 2] == '9')) return 1;
    return 0;
}

static inline uint32_t hjfy_docx_decode_ts1_char(uint32_t ch) {
    switch (ch) {
    case 0x18: return 0x2190; /* ← */
    case 0x19: return 0x2192; /* → */
    case 0x3C: return 0x27E8; /* ⟨ */
    case 0x3D: return 0x2212; /* − \textminus */
    case 0x3E: return 0x27E9; /* ⟩ */
    case 0x5E: return 0x2191; /* ↑ */
    case 0x5F: return 0x2193; /* ↓ */
    case 0x84: return 0x2020; /* † */
    case 0x85: return 0x2021; /* ‡ */
    case 0x88: case 0x8B: return 0x2022; /* • */
    case 0xA7: return 0x00A7; /* § */
    case 0xA9: return 0x00A9; /* © */
    case 0xAE: return 0x00AE; /* ® */
    case 0xB0: return 0x00B0; /* ° */
    case 0xB1: return 0x00B1; /* ± */
    case 0xB5: return 0x00B5; /* µ */
    case 0xD6: return 0x00D7; /* × */
    case 0xF6: return 0x00F7; /* ÷ */
    default:
        return (ch >= 0x20 && ch <= 0x7E) ? ch : 0;
    }
}

static inline void hjfy_docx_extract_box_text_rec(halfword p, char *buf, size_t *pos, size_t cap, int depth) {
    if (depth > 12) return;
    while (p != -268435455L && *pos + 4 < cap) {
        if (p >= himemmin) {
            internalfontnumber f = (internalfontnumber)zmem[p].hh.b0;
            uint32_t ch = (uint32_t)zmem[p].hh.b1;
            char tfn[64];
            hjfy_read_tex_font_name(f, tfn, sizeof(tfn));
            if (hjfy_docx_is_omx_font(tfn)) {
                uint32_t d = hjfy_docx_decode_omx_delim(tfn, ch);
                if (d != 0) {
                    hjfy_docx_append_utf8_buf(d, buf, pos, cap);
                }
            } else if (strstr(tfn, "matha") != NULL) {
                uint32_t sym = 0;
                if (ch == 0x70) sym = '(';
                else if (ch == 0x71) sym = ')';
                else if (ch == 0x72) sym = '[';
                else if (ch == 0x73) sym = ']';
                else if (ch == 0x74) sym = '{';
                else if (ch == 0x75) sym = '}';
                else if (ch == 0x78) sym = 0x27E8;
                else if (ch == 0x79) sym = 0x27E9;
                else if (ch == 0x7C) sym = '|';
                else if (ch == 0x7D) sym = 0x2016;
                if (sym != 0) hjfy_docx_append_utf8_buf(sym, buf, pos, cap);
            } else if (strstr(tfn, "cmsy") != NULL || strstr(tfn, "txsy") != NULL || strstr(tfn, "lmsy") != NULL) {
                uint32_t sym = 0;
                if (ch == 0x79) sym = 0x2020;      /* † */
                else if (ch == 0x7A) sym = 0x2021; /* ‡ */
                else if (ch == 0x03) sym = 0x2217; /* ∗ */
                else if (ch == 0x78) sym = 0x00A7; /* § */
                else if (ch == 0x7B) sym = 0x00B6; /* ¶ */
                else if (ch == 0x0F) sym = 0x2022; /* • */
                else if (ch == 0x00) sym = 0x2212; /* − */
                else if (ch == 0x62) sym = 0x230A; /* ⌊ */
                else if (ch == 0x63) sym = 0x230B; /* ⌋ */
                else if (ch == 0x64) sym = 0x2308; /* ⌈ */
                else if (ch == 0x65) sym = 0x2309; /* ⌉ */
                else if (ch == 0x66) sym = '{';
                else if (ch == 0x67) sym = '}';
                else if (ch == 0x68) sym = 0x27E8; /* ⟨ */
                else if (ch == 0x69) sym = 0x27E9; /* ⟩ */
                else if (ch == 0x6A) sym = '|';
                else if (ch == 0x6B) sym = 0x2016; /* ‖ */
                if (sym != 0) {
                    hjfy_docx_append_utf8_buf(sym, buf, pos, cap);
                }
            } else if (strstr(tfn, "umvs") != NULL || strstr(tfn, "marvosym") != NULL) {
                uint32_t sym = 0;
                if (ch == 0x42) sym = 0x2709;      /* ✉ \Letter */
                else if (ch == 0x43) sym = 0x260E; /* ☎ \Telefon */
                else if (ch == 0x44) sym = 0x2706; /* ✆ \Mobilefone */
                else if (ch == 0x34) sym = 0x2713; /* ✓ */
                else if (ch == 0x36) sym = 0x2717; /* ✗ */
                if (sym != 0) {
                    hjfy_docx_append_utf8_buf(sym, buf, pos, cap);
                }
            } else if (strstr(tfn, "bbding") != NULL || strstr(tfn, "pzd") != NULL) {
                uint32_t sym = 0;
                if (ch == 0x29) sym = 0x2709;      /* ✉ \Envelope / \ding{41} */
                else if (ch == 0x25 || ch == 0x2A) sym = 0x260E; /* ☎ \Phone / \ding{37} */
                else if (ch == 0x33) sym = 0x2713; /* ✓ \Checkmark / \ding{51} */
                else if (ch == 0x34) sym = 0x2714; /* ✔ \CheckmarkBold / \ding{52} */
                else if (ch == 0x37) sym = 0x2717; /* ✗ \XSolid / \ding{55} */
                else if (ch == 0x38) sym = 0x2718; /* ✘ \XSolidBold / \ding{56} */
                else if (ch == 0x46) sym = 0x2726; /* ✦ \ding{70} */
                else if (ch == 0x48) sym = 0x2605; /* ★ \ding{72} */
                if (sym != 0) {
                    hjfy_docx_append_utf8_buf(sym, buf, pos, cap);
                }
            } else if (strstr(tfn, "fontawesometwo") != NULL || strstr(tfn, "fontawesomeone") != NULL
                || strstr(tfn, "FontAwesome") != NULL || strstr(tfn, "fontawesome") != NULL
                || strncmp(tfn, "fa5", 3) == 0 || strncmp(tfn, "fa6", 3) == 0
                || strncmp(tfn, "fa7", 3) == 0 || strncmp(tfn, "academicons", 11) == 0) {
                uint32_t sym = 0;
                if (strstr(tfn, "fontawesometwo") != NULL) {
                    if (ch == 0x51 || ch == 0x52) sym = 0x2709; /* ✉ \faEnvelopeO / \faEnvelope */
                    else if (ch == 0x1A || ch == 0x1D || ch == 0xCB || ch == 0xCC || ch == 0xCD) sym = 0x2713; /* ✓ */
                    else if (ch == 0xE9 || ch == 0xEA || ch == 0xEB) sym = 0x2717; /* ✗ */
                } else if (strstr(tfn, "fontawesomeone") != NULL) {
                    if (ch == 0x10) sym = 0x2709; /* ✉ \faEnvelopeSquare */
                    else if (ch == 0xC4) sym = 0x2713; /* ✓ \faCheckO */
                }
                if (sym != 0) {
                    hjfy_docx_append_utf8_buf(sym, buf, pos, cap);
                }
            } else if (hjfy_docx_is_ts1_font(tfn)) {
                uint32_t sym = hjfy_docx_decode_ts1_char(ch);
                if (sym != 0) {
                    hjfy_docx_append_utf8_buf(sym, buf, pos, cap);
                }
            } else if (ch >= 0x20 && ch <= 0x7E) {
                hjfy_docx_append_utf8_buf(ch, buf, pos, cap);
            }
        } else {
            quarterword t = zmem[p].hh.b0;
            if (t == 1) { /* vlist_node: check for stacked extensible OMX delimiter (\Biggl\{ etc.) */
                halfword inner = zmem[p + 5].hh.v.RH;
                int handled_ext = 0;
                if (inner != -268435455L && inner < himemmin && zmem[inner].hh.b0 == 0) {
                    halfword first_c = zmem[inner + 5].hh.v.RH;
                    if (first_c != -268435455L && first_c >= himemmin) {
                        internalfontnumber f = (internalfontnumber)zmem[first_c].hh.b0;
                        uint32_t ch = (uint32_t)zmem[first_c].hh.b1;
                        char tfn[64];
                        hjfy_read_tex_font_name(f, tfn, sizeof(tfn));
                        if (strstr(tfn, "cmex") != NULL || strstr(tfn, "lmex") != NULL
                            || strstr(tfn, "txex") != NULL || strstr(tfn, "mathx") != NULL
                            || strstr(tfn, "MnSymbolE") != NULL || strstr(tfn, "mnsymbole") != NULL) {
                            uint32_t d = hjfy_docx_decode_omx_delim(tfn, ch);
                            if (d != 0) {
                                hjfy_docx_append_utf8_buf(d, buf, pos, cap);
                                handled_ext = 1;
                            }
                        }
                    }
                }
                if (!handled_ext) {
                    hjfy_docx_extract_box_text_rec(inner, buf, pos, cap, depth + 1);
                }
            } else if (t == 0 || t == 13) {
                hjfy_docx_extract_box_text_rec(zmem[p + 5].hh.v.RH, buf, pos, cap, depth + 1);
            } else if (t == 6) { /* ligature_node */
                hjfy_docx_extract_box_text_rec(zmem[p + 1].hh.v.RH, buf, pos, cap, depth + 1);
            } else if (HJFY_NODE_IS_CJK(p)) {
                hjfy_docx_append_utf8_buf(HJFY_NODE_CP(p), buf, pos, cap);
            } else if (t == 10) { /* glue_node */
                halfword spec = zmem[p + 1].hh.v.LH;
                if (spec != -268435455L && zmem[spec + 1].cint > 65536 && (*pos == 0 || buf[*pos - 1] != ' ')) {
                    hjfy_docx_append_utf8_buf(' ', buf, pos, cap);
                }
            }
        }
        p = zmem[p].hh.v.RH;
    }
}

/* Forward declaration for math field walker */
static inline void hjfy_docx_walk_mlist(uint32_t math_id, halfword q, smallnumber style, int depth);

static inline void hjfy_docx_emit_math_char_field(uint32_t math_id, halfword field_addr, uint8_t noad_type, smallnumber style) {
    uint8_t fam = (uint8_t)zmem[field_addr].hh.b0;
    uint8_t code = (uint8_t)zmem[field_addr].hh.b1;
    smallnumber cur_sz = (style < 4) ? 0 : (smallnumber)(16 * ((style - 2) / 2));
    internalfontnumber f = zeqtb[27693 + (integer)fam + (integer)cur_sz].hh.v.RH;
    if (f <= 0) {
        f = zeqtb[27693 + (integer)fam].hh.v.RH;
    }
    char tfn[64];
    hjfy_read_tex_font_name(f, tfn, sizeof(tfn));
    hjfy_docx_math_push_op(
        math_id,
        HJFY_MATH_OP_SYMBOL,
        (uint32_t)code,
        (((uint32_t)noad_type) << 8) | (uint32_t)fam,
        tfn,
        strlen(tfn)
    );
}

/* Find the first TABLE_START anchor inside a box subtree (e.g. \begin{aligned}/\begin{pmatrix}),
 * skipping over real inline math spans (`math_node(before)` followed by `ANCHOR_MATH`) so a nested
 * `\begin{cases}` / `\begin{pmatrix}` inside an `fleqn` display equation or `\boxed{...}` is not
 * mistaken for the entire sub_box, which would drop the outer formula and equation number. */
static inline uint32_t hjfy_docx_find_table_anchor(halfword p, int depth) {
    if (depth > 16) return 0;
    int math_depth = 0;
    uint8_t math_skip_stack[16];
    int skip_count = 0;
    while (p != -268435455L) {
        if (p < himemmin) {
            quarterword t = zmem[p].hh.b0;
            if (t == 9) { /* math_node: subtype 0 = before, 1 = after */
                quarterword sub = zmem[p].hh.b1;
                if (sub == 0) {
                    halfword nxt = zmem[p].hh.v.RH;
                    uint8_t should_skip = (nxt != -268435455L && nxt < himemmin
                        && HJFY_NODE_IS_DOCX_ANCHOR(nxt)
                        && HJFY_DOCX_ANCHOR_KIND(nxt) == HJFY_DOCX_ANCHOR_MATH) ? 1 : 0;
                    if (math_depth < 16) {
                        math_skip_stack[math_depth] = should_skip;
                    }
                    math_depth++;
                    if (should_skip) skip_count++;
                } else if (sub == 1 && math_depth > 0) {
                    math_depth--;
                    if (math_depth < 16 && math_skip_stack[math_depth]) {
                        if (skip_count > 0) skip_count--;
                    }
                }
            } else if (skip_count == 0) {
                if (HJFY_NODE_IS_DOCX_ANCHOR(p) && HJFY_DOCX_ANCHOR_KIND(p) == HJFY_DOCX_ANCHOR_TABLE_START) {
                    return HJFY_DOCX_ANCHOR_HANDLE(p);
                }
                if (t == 0 || t == 1) {
                    uint32_t found = hjfy_docx_find_table_anchor(zmem[p + 5].hh.v.RH, depth + 1);
                    if (found != 0) return found;
                }
            }
        }
        p = zmem[p].hh.v.RH;
    }
    return 0;
}

/* Find the first MATH anchor inside a box subtree (e.g. amsmath [fleqn] equation, \boxed, \colorbox). */
static inline uint32_t hjfy_docx_find_math_anchor(halfword p, int depth) {
    if (depth > 16) return 0;
    while (p != -268435455L) {
        if (p < himemmin) {
            if (HJFY_NODE_IS_DOCX_ANCHOR(p) && HJFY_DOCX_ANCHOR_KIND(p) == HJFY_DOCX_ANCHOR_MATH) {
                return HJFY_DOCX_ANCHOR_HANDLE(p);
            }
            quarterword t = zmem[p].hh.b0;
            if (t == 0 || t == 1) {
                uint32_t found = hjfy_docx_find_math_anchor(zmem[p + 5].hh.v.RH, depth + 1);
                if (found != 0) return found;
            }
        }
        p = zmem[p].hh.v.RH;
    }
    return 0;
}

static inline int hjfy_docx_looks_like_eqno(const char *s, size_t len) {
    while (len > 0 && (s[0] == ' ' || s[0] == '\t')) { s++; len--; }
    while (len > 0 && (s[len - 1] == ' ' || s[len - 1] == '\t')) { len--; }
    if (len < 3 || len > 24) return 0;
    if (!((s[0] == '(' && s[len - 1] == ')') || (s[0] == '[' && s[len - 1] == ']'))) return 0;
    int has_digit = 0;
    for (size_t i = 1; i + 1 < len; i++) {
        if (s[i] >= '0' && s[i] <= '9') { has_digit = 1; break; }
    }
    return has_digit;
}

static inline void hjfy_docx_flush_subbox_text(uint32_t math_id, char *buf, size_t *pos, int is_top_display, int emitted_math) {
    if (*pos == 0) return;
    if (is_top_display && emitted_math && hjfy_docx_looks_like_eqno(buf, *pos)) {
        hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_EQNO, 0, 0, buf, *pos);
    } else {
        hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_TEXT, 0, 0, buf, *pos);
    }
    *pos = 0;
    buf[0] = '\0';
}

/* Walk a math sub_box known to contain an embedded ANCHOR_MATH, emitting MATH_REF
 * for embedded formulas while skipping their already-rendered hlist glyphs between
 * math_on/math_off nodes and preserving non-math text or fleqn equation numbers. */
static inline void hjfy_docx_walk_math_subbox(
    uint32_t math_id,
    halfword p,
    int is_top_display,
    int *emitted_math,
    int depth
) {
    if (depth > 16 || depth < -16) return;
    int in_math = 0;
    char txt[256];
    size_t pos = 0;
    txt[0] = '\0';
    while (p != -268435455L) {
        if (p >= himemmin) {
            if (in_math == 0) {
                internalfontnumber f = (internalfontnumber)zmem[p].hh.b0;
                uint32_t ch = (uint32_t)zmem[p].hh.b1;
                char tfn[64];
                hjfy_read_tex_font_name(f, tfn, sizeof(tfn));
                if (!hjfy_docx_is_omx_font(tfn)) {
                    if (hjfy_docx_is_ts1_font(tfn)) {
                        uint32_t sym = hjfy_docx_decode_ts1_char(ch);
                        if (sym != 0) {
                            hjfy_docx_append_utf8_buf(sym, txt, &pos, sizeof(txt));
                        }
                    } else if (ch >= 0x20 && ch <= 0x7E) {
                        hjfy_docx_append_utf8_buf(ch, txt, &pos, sizeof(txt));
                    }
                }
            }
        } else {
            if (HJFY_NODE_IS_DOCX_ANCHOR(p)) {
                uint8_t k = HJFY_DOCX_ANCHOR_KIND(p);
                uint32_t h = HJFY_DOCX_ANCHOR_HANDLE(p);
                if (k == HJFY_DOCX_ANCHOR_MATH && h != 0 && h != math_id) {
                    hjfy_docx_flush_subbox_text(math_id, txt, &pos, is_top_display, *emitted_math);
                    hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_MATH_REF, h, 0, NULL, 0);
                    *emitted_math = 1;
                } else if (k == HJFY_DOCX_ANCHOR_TABLE_START && h != 0 && in_math == 0) {
                    hjfy_docx_flush_subbox_text(math_id, txt, &pos, is_top_display, *emitted_math);
                    hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_TABLE_REF, h, 0, NULL, 0);
                    *emitted_math = 1;
                }
            } else {
                quarterword t = zmem[p].hh.b0;
                if (t == 9) { /* math_node */
                    if (zmem[p].hh.b1 == 0) in_math++;
                    else if (in_math > 0) in_math--;
                } else if (in_math == 0) {
                    if (t == 0 || t == 1) {
                        halfword inner = zmem[p + 5].hh.v.RH;
                        uint32_t ntbl = hjfy_docx_find_table_anchor(inner, 0);
                        if (ntbl != 0) {
                            hjfy_docx_flush_subbox_text(math_id, txt, &pos, is_top_display, *emitted_math);
                            hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_TABLE_REF, ntbl, 0, NULL, 0);
                            *emitted_math = 1;
                        } else if (hjfy_docx_find_math_anchor(inner, 0) != 0) {
                            hjfy_docx_flush_subbox_text(math_id, txt, &pos, is_top_display, *emitted_math);
                            hjfy_docx_walk_math_subbox(math_id, inner, is_top_display, emitted_math, depth + 1);
                        } else {
                            char btxt[256];
                            btxt[0] = '\0';
                            size_t bpos = 0;
                            hjfy_docx_extract_box_text_rec(inner, btxt, &bpos, sizeof(btxt), 0);
                            if (bpos > 0) {
                                if (is_top_display && *emitted_math && hjfy_docx_looks_like_eqno(btxt, bpos)) {
                                    hjfy_docx_flush_subbox_text(math_id, txt, &pos, is_top_display, *emitted_math);
                                    hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_EQNO, 0, 0, btxt, bpos);
                                } else {
                                    for (size_t i = 0; i < bpos && pos + 1 < sizeof(txt); i++) {
                                        txt[pos++] = btxt[i];
                                    }
                                    txt[pos] = '\0';
                                }
                            }
                        }
                    } else if (t == 6) { /* ligature_node */
                        hjfy_docx_extract_box_text_rec(zmem[p + 1].hh.v.RH, txt, &pos, sizeof(txt), 0);
                    } else if (HJFY_NODE_IS_CJK(p)) {
                        hjfy_docx_append_utf8_buf(HJFY_NODE_CP(p), txt, &pos, sizeof(txt));
                    } else if (t == 10) {
                        halfword spec = zmem[p + 1].hh.v.LH;
                        if (spec != -268435455L && zmem[spec + 1].cint > 65536 && pos > 0 && txt[pos - 1] != ' ') {
                            hjfy_docx_append_utf8_buf(' ', txt, &pos, sizeof(txt));
                        }
                    }
                }
            }
        }
        p = zmem[p].hh.v.RH;
    }
    hjfy_docx_flush_subbox_text(math_id, txt, &pos, is_top_display, *emitted_math);
}

static inline void hjfy_docx_walk_math_field(uint32_t math_id, halfword field_addr, uint8_t noad_type, smallnumber style, int depth) {
    if (depth > 24) return;
    halfword mtype = zmem[field_addr].hh.v.RH;
    if (mtype == 1 || mtype == 4) { /* math_char / math_text_char */
        hjfy_docx_emit_math_char_field(math_id, field_addr, noad_type, style);
    } else if (mtype == 2) { /* sub_box */
        halfword box = zmem[field_addr].hh.v.LH;
        if (box != -268435455L && box < himemmin) {
            halfword inner = zmem[box + 5].hh.v.RH;
            uint32_t nested_tbl = hjfy_docx_find_table_anchor(inner, 0);
            if (nested_tbl != 0) {
                hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_TABLE_REF, nested_tbl, 0, NULL, 0);
            } else if (hjfy_docx_find_math_anchor(inner, 0) != 0) {
                int brace_kind = hjfy_docx_box_bracefill_kind(inner, 0);
                if (brace_kind != 0) {
                    hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_GROUPCHR_START, (brace_kind == 2) ? 1u : 0u, 0, NULL, 0);
                }
                int emitted_math = 0;
                int is_top_display = (brace_kind == 0 && style == 0 && depth <= 2) ? 1 : 0;
                hjfy_docx_walk_math_subbox(math_id, inner, is_top_display, &emitted_math, 0);
                if (brace_kind != 0) {
                    hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_GROUPCHR_END, 0, 0, NULL, 0);
                }
            } else {
                char txt[512];
                txt[0] = '\0';
                size_t pos = 0;
                hjfy_docx_extract_box_text_rec(inner, txt, &pos, sizeof(txt), 0);
                if (pos > 0) {
                    hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_TEXT, 0, 0, txt, pos);
                }
            }
        }
    } else if (mtype == 3) { /* sub_mlist */
        halfword sub = zmem[field_addr].hh.v.LH;
        if (sub != -268435455L) {
            hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_GROUP_START, 0, 0, NULL, 0);
            hjfy_docx_walk_mlist(math_id, sub, style, depth + 1);
            hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_GROUP_END, 0, 0, NULL, 0);
        }
    }
}

static inline void hjfy_docx_walk_noad_scripts(uint32_t math_id, halfword q, smallnumber style, int depth) {
    smallnumber script_style = (style < 4) ? 4 : 6;
    uint32_t op_limits = (zmem[q].hh.b0 == 17) ? (0x80u | ((uint32_t)zmem[q].hh.b1 & 0x03u)) : 0u;
    if (zmem[q + 3].hh.v.RH != 0) { /* subscr */
        hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_SUB_START, op_limits, 0, NULL, 0);
        hjfy_docx_walk_math_field(math_id, q + 3, 16, script_style, depth + 1);
        hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_SUB_END, 0, 0, NULL, 0);
    }
    if (zmem[q + 2].hh.v.RH != 0) { /* supscr */
        hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_SUP_START, op_limits, 0, NULL, 0);
        hjfy_docx_walk_math_field(math_id, q + 2, 16, script_style, depth + 1);
        hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_SUP_END, 0, 0, NULL, 0);
    }
}

static inline void hjfy_docx_walk_mlist(uint32_t math_id, halfword q, smallnumber style, int depth) {
    if (depth > 24) return;
    int prev_was_raised_box = 0;
    while (q != -268435455L) {
        if (q >= himemmin) break;
        quarterword t = zmem[q].hh.b0;
        int cur_is_raised_box = 0;
        switch (t) {
        case 10: { /* glue_node: explicit math spacing (\quad, \qquad, \ , \enspace) */
            halfword spec = zmem[q + 1].hh.v.LH;
            if (spec != -268435455L && zmem[spec + 1].cint >= 131072) {
                hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_TEXT, 0, 0, " ", 1);
            }
            break;
        }
        case 11: { /* kern_node: detect LaTeX `\r@@t` negative \mkern after raised \rootbox, or wide space kern */
            scaled kw = zmem[q + 1].cint;
            if (prev_was_raised_box && kw < -65536) {
                hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_RADICAL_JOIN, 0, 0, NULL, 0);
            } else if (kw >= 196608) {
                hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_TEXT, 0, 0, " ", 1);
            }
            break;
        }
        case 14: /* style_node */
            style = zmem[q].hh.b1;
            break;
        case 15: { /* choice_node */
            halfword branch = -268435455L;
            switch (style / 2) {
            case 0: branch = zmem[q + 1].hh.v.LH; break;
            case 1: branch = zmem[q + 1].hh.v.RH; break;
            case 2: branch = zmem[q + 2].hh.v.LH; break;
            default: branch = zmem[q + 2].hh.v.RH; break;
            }
            if (branch != -268435455L) {
                hjfy_docx_walk_mlist(math_id, branch, style, depth + 1);
            }
            break;
        }
        case 16: /* ord_noad */
        case 17: /* op_noad */
        case 18: /* bin_noad */
        case 19: /* rel_noad */
        case 20: /* open_noad */
        case 21: /* close_noad */
        case 22: /* punct_noad */
        case 23: /* inner_noad */
            if (t == 16 && zmem[q + 1].hh.v.RH == 2) {
                halfword box = zmem[q + 1].hh.v.LH;
                if (box != -268435455L && box < himemmin && zmem[box + 4].cint < 0) {
                    cur_is_raised_box = 1;
                }
            }
            if (t == 17) {
                hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_OP_LIMITS, (uint32_t)zmem[q].hh.b1, 0, NULL, 0);
            }
            hjfy_docx_walk_math_field(math_id, q + 1, t, style, depth + 1);
            hjfy_docx_walk_noad_scripts(math_id, q, style, depth);
            break;
        case 24: /* radical_noad */
            hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_RADICAL_START, 0, 0, NULL, 0);
            hjfy_docx_walk_math_field(math_id, q + 1, 16, style, depth + 1);
            hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_RADICAL_END, 0, 0, NULL, 0);
            hjfy_docx_walk_noad_scripts(math_id, q, style, depth);
            break;
        case 25: { /* fraction_noad: q+1=thickness, q+2=num, q+3=den, q+4=left_delim, q+5=right_delim */
            scaled thick = zmem[q + 1].cint;
            hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_FRAC_START, (thick == 0) ? 0u : 1u, 0, NULL, 0);
            uint8_t lfam = (uint8_t)zmem[q + 4].qqqq.b0;
            uint8_t lcode = (uint8_t)zmem[q + 4].qqqq.b1;
            uint8_t rfam = (uint8_t)zmem[q + 5].qqqq.b0;
            uint8_t rcode = (uint8_t)zmem[q + 5].qqqq.b1;
            if (lcode != 0 || lfam != 0 || rcode != 0 || rfam != 0) {
                char ltfn[64], rtfn[64], combined[136];
                hjfy_read_tex_font_name(zeqtb[27693 + (integer)lfam].hh.v.RH, ltfn, sizeof(ltfn));
                hjfy_read_tex_font_name(zeqtb[27693 + (integer)rfam].hh.v.RH, rtfn, sizeof(rtfn));
                snprintf(combined, sizeof(combined), "%s|%s", ltfn, rtfn);
                hjfy_docx_math_push_op(
                    math_id,
                    HJFY_MATH_OP_FRAC_DELIMS,
                    (((uint32_t)lfam) << 8) | (uint32_t)lcode,
                    (((uint32_t)rfam) << 8) | (uint32_t)rcode,
                    combined,
                    strlen(combined)
                );
            }
            hjfy_docx_walk_math_field(math_id, q + 2, 16, style, depth + 1);
            hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_FRAC_DEN, 0, 0, NULL, 0);
            hjfy_docx_walk_math_field(math_id, q + 3, 16, style, depth + 1);
            hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_FRAC_END, 0, 0, NULL, 0);
            break;
        }
        case 26: /* under_noad */
            hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_UNDER_START, 0, 0, NULL, 0);
            hjfy_docx_walk_math_field(math_id, q + 1, 16, style, depth + 1);
            hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_UNDER_END, 0, 0, NULL, 0);
            hjfy_docx_walk_noad_scripts(math_id, q, style, depth);
            break;
        case 27: /* over_noad */
            hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_OVER_START, 0, 0, NULL, 0);
            hjfy_docx_walk_math_field(math_id, q + 1, 16, style, depth + 1);
            hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_OVER_END, 0, 0, NULL, 0);
            hjfy_docx_walk_noad_scripts(math_id, q, style, depth);
            break;
        case 28: { /* accent_noad: q+4 = accent_chr (b0=fam, b1=code) */
            uint8_t afam = (uint8_t)zmem[q + 4].hh.b0;
            uint8_t acode = (uint8_t)zmem[q + 4].hh.b1;
            char atfn[64];
            hjfy_read_tex_font_name(zeqtb[27693 + (integer)afam].hh.v.RH, atfn, sizeof(atfn));
            hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_ACCENT_START, (uint32_t)acode, (uint32_t)afam, atfn, strlen(atfn));
            hjfy_docx_walk_math_field(math_id, q + 1, 16, style, depth + 1);
            hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_ACCENT_END, 0, 0, NULL, 0);
            hjfy_docx_walk_noad_scripts(math_id, q, style, depth);
            break;
        }
        case 29: /* vcenter_noad (often wraps \halign matrix/cases) */
            hjfy_docx_walk_math_field(math_id, q + 1, 16, style, depth + 1);
            hjfy_docx_walk_noad_scripts(math_id, q, style, depth);
            break;
        case 30: { /* left_noad: delimiter in q+1 (qqqq.b0=small_fam, b1=small_char) */
            uint8_t dfam = (uint8_t)zmem[q + 1].qqqq.b0;
            uint8_t dcode = (uint8_t)zmem[q + 1].qqqq.b1;
            char dtfn[64];
            hjfy_read_tex_font_name(zeqtb[27693 + (integer)dfam].hh.v.RH, dtfn, sizeof(dtfn));
            hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_LEFT_DELIM, (uint32_t)dcode, (uint32_t)dfam, dtfn, strlen(dtfn));
            break;
        }
        case 31: { /* right_noad (b1 == 0: \right, b1 == 1: e-TeX \middle) */
            uint8_t dfam = (uint8_t)zmem[q + 1].qqqq.b0;
            uint8_t dcode = (uint8_t)zmem[q + 1].qqqq.b1;
            char dtfn[64];
            hjfy_read_tex_font_name(zeqtb[27693 + (integer)dfam].hh.v.RH, dtfn, sizeof(dtfn));
            if (zmem[q].hh.b1 == 1) {
                /* \middle delimiter: emit as inline symbol inside current \left...\right group */
                if (dcode != 0 || dfam != 0) {
                    hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_SYMBOL, (uint32_t)dcode, (19u << 8) | (uint32_t)dfam, dtfn, strlen(dtfn));
                }
            } else {
                hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_RIGHT_DELIM, (uint32_t)dcode, (uint32_t)dfam, dtfn, strlen(dtfn));
            }
            break;
        }
        default:
            break;
        }
        prev_was_raised_box = cur_is_raised_box;
        q = zmem[q].hh.v.RH;
    }
}

/* Check whether a box tree contains a DOCX layout anchor (PAR / TABLE / IMAGE).
 * Used to skip LaTeX's `$\vcenter{...}$` wrappers around tabular, minipage, parbox, \author. */
static inline int hjfy_docx_box_has_layout_anchor(halfword p, int depth) {
    if (depth > 16) return 0;
    while (p != -268435455L) {
        if (p < himemmin) {
            if (HJFY_NODE_IS_DOCX_ANCHOR(p)) {
                uint8_t k = HJFY_DOCX_ANCHOR_KIND(p);
                if (k == HJFY_DOCX_ANCHOR_PAR || k == HJFY_DOCX_ANCHOR_TABLE_START || k == HJFY_DOCX_ANCHOR_IMAGE) {
                    return 1;
                }
            }
            quarterword t = zmem[p].hh.b0;
            if (t == 8 && (zmem[p].hh.b1 == 14
                || (zmem[p].hh.b1 == 12 && hjfy_docx_resolve_xform_image(zmem[p + 4].hh.v.LH) != 0))) {
                return 1;
            }
            if ((t == 0 || t == 1) && hjfy_docx_box_has_layout_anchor(zmem[p + 5].hh.v.RH, depth + 1)) {
                return 1;
            }
        }
        p = zmem[p].hh.v.RH;
    }
    return 0;
}

static inline int hjfy_docx_mlist_is_layout_wrapper(halfword q) {
    int saw_layout = 0;
    int saw_math = 0;
    while (q != -268435455L) {
        if (q < himemmin) {
            quarterword t = zmem[q].hh.b0;
            if ((t == 16 || t == 29) && zmem[q + 1].hh.v.RH == 2) {
                halfword box = zmem[q + 1].hh.v.LH;
                if (box != -268435455L && box < himemmin
                    && hjfy_docx_box_has_layout_anchor(zmem[box + 5].hh.v.RH, 0)) {
                    saw_layout = 1;
                } else {
                    saw_math = 1;
                }
            } else if (t >= 16 && t <= 31) {
                saw_math = 1;
            }
        }
        q = zmem[q].hh.v.RH;
    }
    return saw_layout && !saw_math;
}

/* Capture an intact noad list right before mlisttohlist() destroys it. */
static inline uint32_t hjfy_docx_capture_mlist(halfword mlist, smallnumber style, uint8_t is_display, halfword eqno_box) {
    if (!hjfy_docx_enabled() || outputactive || mlist == -268435455L) {
        return 0;
    }
    if (!is_display && hjfy_docx_mlist_is_layout_wrapper(mlist)) {
        return 0;
    }
    uint32_t math_id = hjfy_docx_math_begin(is_display);
    if (math_id == 0) return 0;
    hjfy_docx_walk_mlist(math_id, mlist, style, 0);
    if (eqno_box != -268435455L && eqno_box < himemmin) {
        char eqtxt[128];
        eqtxt[0] = '\0';
        size_t pos = 0;
        hjfy_docx_extract_box_text_rec(zmem[eqno_box + 5].hh.v.RH, eqtxt, &pos, sizeof(eqtxt), 0);
        if (pos > 0) {
            hjfy_docx_math_push_op(math_id, HJFY_MATH_OP_EQNO, 0, 0, eqtxt, pos);
        }
    }
    hjfy_docx_math_end(math_id);
    return math_id;
}

/* Collect footnote paragraph anchor IDs inside an insert_node vertical list. */
static inline void hjfy_docx_collect_anchors_in_list(halfword p, uint32_t *out_ids, size_t *out_cnt, size_t max_cnt, int *has_non_par, int depth) {
    if (depth > 16 || depth < -16) return;
    while (p != -268435455L) {
        if (p < himemmin) {
            if (HJFY_NODE_IS_DOCX_ANCHOR(p)) {
                uint8_t k = HJFY_DOCX_ANCHOR_KIND(p);
                uint32_t h = HJFY_DOCX_ANCHOR_HANDLE(p);
                if (k == HJFY_DOCX_ANCHOR_PAR && *out_cnt < max_cnt) {
                    out_ids[(*out_cnt)++] = h;
                } else if (k == HJFY_DOCX_ANCHOR_TABLE_START || k == HJFY_DOCX_ANCHOR_IMAGE) {
                    if (has_non_par) *has_non_par = 1;
                }
            } else {
                quarterword t = zmem[p].hh.b0;
                if (t == 0 || t == 1) {
                    hjfy_docx_collect_anchors_in_list(zmem[p + 5].hh.v.RH, out_ids, out_cnt, max_cnt, has_non_par, depth + 1);
                }
            }
        }
        p = zmem[p].hh.v.RH;
    }
}

/* Extract the first single character node from a tiny hlist (for \oalign accent stacks like \c{C}, \c{c}). */
static inline int hjfy_docx_extract_single_char_in_hlist(halfword p, internalfontnumber *out_f, uint32_t *out_ch) {
    int count = 0;
    while (p != -268435455L) {
        if (p >= himemmin) {
            if (count == 0) {
                *out_f = (internalfontnumber)zmem[p].hh.b0;
                *out_ch = (uint32_t)zmem[p].hh.b1;
            }
            count++;
            if (count > 1) return 0;
        } else {
            quarterword t = zmem[p].hh.b0;
            if (t == 0) {
                if (!hjfy_docx_extract_single_char_in_hlist(zmem[p + 5].hh.v.RH, out_f, out_ch)) {
                    return 0;
                }
                count++;
                if (count > 1) return 0;
            } else if (t == 1 || t == 2 || t == 8) {
                return 0;
            }
        }
        p = zmem[p].hh.v.RH;
    }
    return count == 1;
}

/* Try to decode an inline \oalign vlist_node (e.g. \c{C} = row1:'C', row2:cedilla 0x18) into par_id. */
static inline int hjfy_docx_try_emit_oalign_accent(uint32_t par_id, halfword vlist_head, scaled vshift_sp) {
    internalfontnumber f1 = 0, f2 = 0;
    uint32_t c1 = 0, c2 = 0;
    int rows = 0;
    halfword p = vlist_head;
    while (p != -268435455L) {
        if (p < himemmin) {
            quarterword t = zmem[p].hh.b0;
            if (t == 0) { /* hlist_node row */
                internalfontnumber rf = 0;
                uint32_t rc = 0;
                if (!hjfy_docx_extract_single_char_in_hlist(zmem[p + 5].hh.v.RH, &rf, &rc)) {
                    return 0;
                }
                if (rows == 0) { f1 = rf; c1 = rc; }
                else if (rows == 1) { f2 = rf; c2 = rc; }
                rows++;
                if (rows > 2) return 0;
            } else if (t == 1 || t == 2 || t == 8) {
                return 0;
            }
        }
        p = zmem[p].hh.v.RH;
    }
    if (rows == 2 && c1 >= 0x20 && c1 < 0x7F && (c2 == 0x18 || c2 == 0x0B || c2 == 0x16 || c2 == 0x09 || c2 == 0x5F || c2 == 0x0A)) {
        char tfn1[64], tfn2[64];
        hjfy_read_tex_font_name(f1, tfn1, sizeof(tfn1));
        hjfy_read_tex_font_name(f2, tfn2, sizeof(tfn2));
        scaled fsize1 = (f1 > 0) ? fontsize[f1] : (10 * 65536);
        scaled fsize2 = (f2 > 0) ? fontsize[f2] : fsize1;
        /* Emit accent first, then base char so tex_encoding::compose_tex_accent builds Ç/ç/ş */
        hjfy_docx_par_push_char(par_id, c2, 0, tfn2, "", "", "", fsize2, (int32_t)vshift_sp);
        hjfy_docx_par_push_char(par_id, c1, 0, tfn1, "", "", "", fsize1, (int32_t)vshift_sp);
        return 1;
    }
    return 0;
}

/* Check whether a box subtree contains a block-level anchor (PAR or TABLE_START),
 * used to avoid re-walking \parbox/minipage/nested-tabular inside an inline vlist_node
 * while still walking \multirow{N}{*}{...} and \shortstack{...}. */
static inline int hjfy_docx_subtree_has_block_anchor(halfword p, int depth) {
    if (depth > 16) return 0;
    while (p != -268435455L) {
        if (p < himemmin) {
            if (HJFY_NODE_IS_DOCX_ANCHOR(p)) {
                uint8_t k = HJFY_DOCX_ANCHOR_KIND(p);
                if (k == HJFY_DOCX_ANCHOR_PAR || k == HJFY_DOCX_ANCHOR_TABLE_START) {
                    return 1;
                }
            }
            quarterword t = zmem[p].hh.b0;
            if ((t == 0 || t == 1) && hjfy_docx_subtree_has_block_anchor(zmem[p + 5].hh.v.RH, depth + 1)) {
                return 1;
            }
        }
        p = zmem[p].hh.v.RH;
    }
    return 0;
}

/* Check whether an inline vlist_node is LaTeX OT1's `\textunderscore` (`\vbox{\hrule width.3em}`):
 * a single baseline horizontal rule_node of width ~1pt..12pt and height <= 2pt, with no chars/boxes. */
static inline int hjfy_docx_is_ot1_underscore_vbox(halfword inner) {
    int rule_cnt = 0;
    while (inner != -268435455L) {
        if (inner >= himemmin) return 0;
        quarterword t = zmem[inner].hh.b0;
        if (t == 2) { /* rule_node */
            scaled w = zmem[inner + 1].cint;
            scaled h = zmem[inner + 3].cint;
            scaled d = zmem[inner + 2].cint;
            if (h == -1073741824L) h = 26214; /* default_rule 0.4pt */
            if (d == -1073741824L) d = 0;
            if (w >= 65536 && w <= 12 * 65536 && h >= 0 && h <= 2 * 65536 && d >= 0 && d <= 65536) {
                rule_cnt++;
                if (rule_cnt > 1) return 0;
            } else {
                return 0;
            }
        } else if (t == 0 || t == 1 || t == 6 || t == 8 || t == 3) {
            return 0;
        }
        inner = zmem[inner].hh.v.RH;
    }
    return rule_cnt == 1;
}

/* Walk an unbroken horizontal list and push inline runs/math/images/links/footnotes to `par_id`.
 * `vshift_sp` accumulates TeX `shift_amount` from enclosing inline `hlist_node`s (<0 = \raise, >0 = \lower)
 * so LaTeX2e 2026+ non-math `\textsuperscript`/`\textsubscript` and `\raisebox` preserve vertical alignment. */
static inline void hjfy_docx_walk_hlist_nodes(
    uint32_t par_id,
    halfword p,
    const char *nfss_fam,
    const char *nfss_ser,
    const char *nfss_shp,
    int *in_inline_math,
    scaled enclosing_w,
    scaled enclosing_h,
    scaled vshift_sp,
    int depth
) {
    if (depth > 16 || depth < -16) return;
    internalfontnumber last_font = 0;
    while (p != -268435455L) {
        if (p >= himemmin) {
            if (!*in_inline_math) {
                internalfontnumber f = (internalfontnumber)zmem[p].hh.b0;
                if (f > 0) last_font = f;
                uint32_t ch = (uint32_t)zmem[p].hh.b1;
                char tfn[68];
                hjfy_read_tex_font_name(f, tfn, 64);
                /* Only hint `#t1` for 8-bit TFM fonts (fontec >= 0x80) when LaTeX's active
                 * NFSS encoding (`\f@encoding`) is actually `T1` — fixes custom T1 corporate
                 * fonts (`bytesans`, `fontec=0xDF`) without misclassifying OT1 `ptmr7t`/`rm-lmr`. */
                if (f > 0 && fontec[f] >= 0x80) {
                    char cur_enc[16];
                    hjfy_read_nfss_macro("f@encoding", cur_enc, sizeof(cur_enc));
                    if (strcmp(cur_enc, "T1") == 0) {
                        size_t tl = strlen(tfn);
                        if (tl + 3 < sizeof(tfn)) {
                            memcpy(tfn + tl, "#t1", 4);
                        }
                    }
                }
                scaled fsize = (f > 0) ? fontsize[f] : (10 * 65536);
                hjfy_docx_par_push_char(par_id, ch, 0, tfn, "", "", "", fsize, (int32_t)vshift_sp);
            }
        } else {
            quarterword t = zmem[p].hh.b0;
            if (t == 9) { /* math_node: b1=0 math_on, b1=1 math_off */
                if (zmem[p].hh.b1 == 0) {
                    *in_inline_math += 1;
                } else if (zmem[p].hh.b1 == 1 && *in_inline_math > 0) {
                    *in_inline_math -= 1;
                }
            } else if (HJFY_NODE_IS_DOCX_ANCHOR(p)) {
                uint8_t kind = HJFY_DOCX_ANCHOR_KIND(p);
                uint32_t hid = HJFY_DOCX_ANCHOR_HANDLE(p);
                if (kind == HJFY_DOCX_ANCHOR_MATH) {
                    hjfy_docx_par_push_math_ref(par_id, hid, 0, (int32_t)vshift_sp);
                } else if (kind == HJFY_DOCX_ANCHOR_IMAGE) {
                    hjfy_docx_par_push_image_ref(par_id, hid);
                }
            } else if (*in_inline_math) {
                /* Skip flattened glyphs/rules between math_on and math_off */
            } else if (HJFY_NODE_IS_CJK(p)) {
                uint32_t cp = HJFY_NODE_CP(p);
                /* Restore nominal TeX font size from the 0.92x PDF optical scale */
                scaled fsize = (scaled)(((int64_t)HJFY_NODE_SCALED_SIZE(p) * 100 + 46) / 92);
                const char *cjk_fam = HJFY_NODE_CJK_MONO(p) ? "tt" : "";
                const char *cjk_ser = HJFY_NODE_CJK_BOLD(p) ? "bx" : "";
                const char *cjk_shp = HJFY_NODE_CJK_ITALIC(p) ? "it" : "";
                hjfy_docx_par_push_char(par_id, cp, 1, "", cjk_fam, cjk_ser, cjk_shp, fsize, (int32_t)vshift_sp);
            } else if (t == 6) { /* ligature_node: decode from original input lig_ptr (immune to autoinst TFM slot permutations) */
                internalfontnumber f = (internalfontnumber)zmem[p + 1].hh.b0;
                if (f > 0) last_font = f;
                char tfn[64];
                hjfy_read_tex_font_name(f, tfn, sizeof(tfn));
                scaled fsize = (f > 0) ? fontsize[f] : (10 * 65536);
                unsigned char raw[8];
                size_t raw_len = 0;
                halfword lp = zmem[p + 1].hh.v.RH;
                while (lp != -268435455L && lp >= himemmin && raw_len < sizeof(raw)) {
                    raw[raw_len++] = (unsigned char)zmem[lp].hh.b1;
                    lp = zmem[lp].hh.v.RH;
                }
                uint32_t punct_cp = 0;
                if (raw_len == 3 && raw[0] == '-' && raw[1] == '-' && raw[2] == '-') {
                    punct_cp = 0x2014; /* — */
                } else if (raw_len == 2) {
                    if (raw[0] == '-' && raw[1] == '-') punct_cp = 0x2013;       /* – */
                    else if (raw[0] == '\'' && raw[1] == '\'') punct_cp = 0x201D; /* ” */
                    else if (raw[0] == '`' && raw[1] == '`') punct_cp = 0x201C;   /* “ */
                    else if (raw[0] == ',' && raw[1] == ',') punct_cp = 0x201E;   /* „ */
                    else if (raw[0] == '<' && raw[1] == '<') punct_cp = 0x00AB;   /* « */
                    else if (raw[0] == '>' && raw[1] == '>') punct_cp = 0x00BB;   /* » */
                    else if (raw[0] == '!' && raw[1] == '`') punct_cp = 0x00A1;   /* ¡ */
                    else if (raw[0] == '?' && raw[1] == '`') punct_cp = 0x00BF;   /* ¿ */
                }
                if (punct_cp != 0) {
                    hjfy_docx_par_push_char(par_id, punct_cp, 0, tfn, "", "", "", fsize, (int32_t)vshift_sp);
                } else if (raw_len > 0) {
                    for (size_t li = 0; li < raw_len; ++li) {
                        hjfy_docx_par_push_char(par_id, (uint32_t)raw[li], 0, tfn, "", "", "", fsize, (int32_t)vshift_sp);
                    }
                } else {
                    uint32_t ch = (uint32_t)zmem[p + 1].hh.b1;
                    hjfy_docx_par_push_char(par_id, ch, 0, tfn, "", "", "", fsize, (int32_t)vshift_sp);
                }
            } else if (t == 10) { /* glue_node: skip \leaders inside 0pt \rlap/\llap boxes (depth < 0); only treat stretchable zero-width glue (\hss/\hfil) as word space at top level (depth == 0) so `listings` `columns=fixed` `\hbox{\hss c\hss}` doesn't insert spaces between every character */
                int in_zero_box = (depth < 0);
                if (!(in_zero_box && zmem[p].hh.b1 >= 100)) {
                    halfword spec = zmem[p + 1].hh.v.LH;
                    if (spec != -268435455L
                        && (zmem[spec + 1].cint >= 65536
                            || (depth == 0 && zmem[spec].hh.b0 > 0 && zmem[spec + 2].cint > 0))) {
                        hjfy_docx_par_push_space(par_id);
                    }
                }
            } else if (t == 11) { /* kern_node: treat wide explicit spacing (\quad / \enspace >= 4pt) as space */
                if (zmem[p + 1].cint >= 262144) {
                    hjfy_docx_par_push_space(par_id);
                }
            } else if (t == 0) { /* nested hlist_node (e.g. \mbox, \textsuperscript, \raisebox, \Gscale@box, \rlap) */
                halfword inner = zmem[p + 5].hh.v.RH;
                if (inner != -268435455L) {
                    scaled bw = zmem[p + 1].cint;
                    scaled bh = zmem[p + 3].cint + zmem[p + 2].cint;
                    scaled next_w = enclosing_w;
                    scaled next_h = enclosing_h;
                    /* graphicx \Gscale@box wraps \rlap{\pdfrefximage} (0pt) inside an \hbox of the
                     * exact target scaled width (> 4pt, including 10pt inline icons); preserve it. */
                    if (bw > 4 * 65536 && (next_w <= 0 || bw < next_w)) {
                        next_w = bw;
                        next_h = bh;
                    }
                    scaled next_vshift = vshift_sp + zmem[p + 4].cint;
                    int abs_depth = depth < 0 ? -depth : depth;
                    int next_depth = (bw == 0 || depth < 0) ? -(abs_depth + 1) : (abs_depth + 1);
                    hjfy_docx_walk_hlist_nodes(par_id, inner, nfss_fam, nfss_ser, nfss_shp, in_inline_math, next_w, next_h, next_vshift, next_depth);
                    /* Left-aligned fixed-width label boxes like LaTeX's `\numberline`
                     * (`\hbox to \@tempdima{1.2\hfil}`) end with positive stretchable glue
                     * without leading stretchable glue (unlike `listings`'s `\hbox{\hss c\hss}`).
                     * Emit one word space after them so ToC entries read `1.2 Title` instead of `1.2Title`. */
                    if (bw > 0 && depth >= 0 && !*in_inline_math) {
                        int lead_stretch = 0;
                        if (inner < himemmin && zmem[inner].hh.b0 == 10) {
                            halfword lspec = zmem[inner + 1].hh.v.LH;
                            if (lspec != -268435455L && zmem[lspec].hh.b0 > 0 && zmem[lspec + 2].cint > 0) {
                                lead_stretch = 1;
                            }
                        }
                        if (!lead_stretch) {
                            halfword last_n = inner;
                            while (zmem[last_n].hh.v.RH != -268435455L) {
                                last_n = zmem[last_n].hh.v.RH;
                            }
                            if (last_n != inner && last_n < himemmin && zmem[last_n].hh.b0 == 10) {
                                halfword rspec = zmem[last_n + 1].hh.v.LH;
                                if (rspec != -268435455L && zmem[rspec].hh.b0 > 0 && zmem[rspec + 2].cint > 0) {
                                    hjfy_docx_par_push_space(par_id);
                                }
                            }
                        }
                    }
                }
            } else if (t == 1) { /* inline vlist_node (\oalign accents, OT1 \textunderscore, \multirow, \shortstack) */
                halfword inner = zmem[p + 5].hh.v.RH;
                if (inner != -268435455L && hjfy_docx_is_ot1_underscore_vbox(inner)) {
                    char utfn[64];
                    utfn[0] = '\0';
                    scaled ufsize = 10 * 65536;
                    if (last_font > 0) {
                        hjfy_read_tex_font_name(last_font, utfn, sizeof(utfn));
                        ufsize = fontsize[last_font];
                    }
                    hjfy_docx_par_push_char(par_id, 0x5Fu, 1, utfn, "", "", "", ufsize, (int32_t)vshift_sp);
                } else if (inner != -268435455L && !hjfy_docx_try_emit_oalign_accent(par_id, inner, vshift_sp)
                    && !hjfy_docx_subtree_has_block_anchor(inner, 0)) {
                    int abs_depth = depth < 0 ? -depth : depth;
                    int row_idx = 0;
                    halfword vp = inner;
                    while (vp != -268435455L) {
                        if (vp < himemmin) {
                            quarterword vt = zmem[vp].hh.b0;
                            if (vt == 0 || vt == 1) {
                                halfword vinner = zmem[vp + 5].hh.v.RH;
                                if (vinner != -268435455L) {
                                    if (row_idx > 0) {
                                        hjfy_docx_par_push_space(par_id);
                                    }
                                    hjfy_docx_walk_hlist_nodes(par_id, vinner, nfss_fam, nfss_ser, nfss_shp, in_inline_math, enclosing_w, enclosing_h, vshift_sp, abs_depth + 1);
                                    row_idx++;
                                }
                            }
                        }
                        vp = zmem[vp].hh.v.RH;
                    }
                }
            } else if (t == 3) { /* insert_node: \footnote{...} */
                uint32_t fn_pars[32];
                size_t fn_cnt = 0;
                int has_non_par = 0;
                hjfy_docx_collect_anchors_in_list(zmem[p + 4].hh.v.LH, fn_pars, &fn_cnt, 32, &has_non_par, 0);
                if (fn_cnt > 0 && !has_non_par) {
                    uint32_t fn_id = hjfy_docx_register_footnote(fn_pars, fn_cnt);
                    if (fn_id != 0) {
                        hjfy_docx_par_push_footnote_ref(par_id, fn_id);
                    }
                }
            } else if (t == 8) { /* other whatsit_node */
                quarterword sub = zmem[p].hh.b1;
                if (sub == 14 || sub == 12) { /* pdf_refximage_node or pdf_refxform_node (clip/trim/viewport) */
                    integer objnum = (sub == 14)
                        ? zmem[p + 4].hh.v.LH
                        : hjfy_docx_resolve_xform_image(zmem[p + 4].hh.v.LH);
                    if (objnum != 0) {
                        scaled w = zmem[p + 1].cint;
                        scaled h = zmem[p + 3].cint + zmem[p + 2].cint;
                        if (enclosing_w > 0 && enclosing_w < w) {
                            if (enclosing_h > 0 && enclosing_h < h) {
                                h = enclosing_h;
                            } else if (w > 0 && h > 0) {
                                h = (scaled)(((int64_t)h * (int64_t)enclosing_w) / (int64_t)w);
                            }
                            w = enclosing_w;
                        }
                        uint32_t img_id = hjfy_docx_get_or_register_image(objnum, w, h);
                        if (img_id != 0) {
                            hjfy_docx_par_push_image_ref(par_id, img_id);
                        }
                    }
                } else if (sub == 16) { /* pdf_start_link_node */
                    halfword act = zmem[p + 5].hh.v.RH;
                    if (act != -268435455L && act < himemmin) {
                        quarterword atype = zmem[act].hh.b0;
                        char raw_act[512];
                        if (atype == 3) { /* user action -> extract /URI(...) */
                            size_t n = hjfy_docx_read_token_list(zmem[act + 2].hh.v.LH, raw_act, sizeof(raw_act));
                            if (n > 0) {
                                const char *uri_p = strstr(raw_act, "/URI(");
                                if (!uri_p) uri_p = strstr(raw_act, "/URI (");
                                if (uri_p) {
                                    const char *start = strchr(uri_p, '(');
                                    const char *end = start ? strchr(start + 1, ')') : NULL;
                                    if (start && end && end > start + 1) {
                                        hjfy_docx_par_push_link_start(par_id, start + 1, (size_t)(end - start - 1), 1);
                                    }
                                }
                            }
                        } else if (atype == 1 && (zmem[act].hh.b1 % 2) == 1) { /* named internal goto */
                            size_t n = hjfy_docx_read_token_list(zmem[act].hh.v.RH, raw_act, sizeof(raw_act));
                            if (n > 0) {
                                hjfy_docx_par_push_link_start(par_id, raw_act, n, 0);
                            }
                        }
                    }
                } else if (sub == 17) { /* pdf_end_link_node */
                    hjfy_docx_par_push_link_end(par_id);
                } else if (sub == 19) { /* pdf_dest_node */
                    if (zmem[p + 5].hh.b1 > 0) {
                        char dname[256];
                        size_t n = hjfy_docx_read_token_list(zmem[p + 5].hh.v.RH, dname, sizeof(dname));
                        if (n > 0) {
                            hjfy_docx_par_push_dest(par_id, dname, n);
                        }
                    }
                }
            }
        }
        p = zmem[p].hh.v.RH;
    }
}

typedef struct {
    halfword head;
    char env_name[64];
    uint8_t list_depth;
    uint8_t valid;
} HjfyDocxParStartCtx;

static HjfyDocxParStartCtx hjfy_docx_par_ctx[64];

/* Snapshot \@currenvir and \@listdepth when a paragraph starts in znewgraf(),
 * BEFORE a subsequent \begin{itemize}/\end{itemize}/\[ mutates them prior to \par. */
static inline void hjfy_docx_record_par_start(void) {
    if (!hjfy_docx_enabled() || outputactive) return;
    if (nestptr >= 0 && nestptr < 64) {
        HjfyDocxParStartCtx *ctx = &hjfy_docx_par_ctx[nestptr];
        ctx->head = curlist.headfield;
        hjfy_read_nfss_macro("@currenvir", ctx->env_name, sizeof(ctx->env_name));
        ctx->list_depth = hjfy_docx_read_list_depth();
        ctx->valid = 1;
    }
}

/* Detect paragraph horizontal alignment from TeX's \leftskip (eqtb 26635) and
 * \rightskip (eqtb 26636) glue specs right before linebreak():
 * 0 = Default (justified / neither stretches), 1 = Left (\raggedright / \flushleft),
 * 2 = Center (\centering / \center), 3 = Right (\raggedleft / \flushright). */
static inline uint8_t hjfy_docx_detect_par_align(void) {
    halfword lspec = zeqtb[26635].hh.v.RH;
    halfword rspec = zeqtb[26636].hh.v.RH;
    int l_inf = (lspec != -268435455L && lspec != membot
        && zmem[lspec].hh.b0 >= 1 && zmem[lspec + 2].cint > 0);
    int r_inf = (rspec != -268435455L && rspec != membot
        && zmem[rspec].hh.b0 >= 1 && zmem[rspec + 2].cint > 0);
    if (l_inf && r_inf) return 2;
    if (l_inf && !r_inf) return 3;
    if (!l_inf && r_inf) return 1;
    /* Also handle ragged2e's finite stretch (\RaggedRight / \RaggedLeft: 0pt plus >= 10pt). */
    int l_fin = (lspec != -268435455L && lspec != membot
        && zmem[lspec].hh.b0 == 0 && zmem[lspec + 2].cint >= 10 * 65536);
    int r_fin = (rspec != -268435455L && rspec != membot
        && zmem[rspec].hh.b0 == 0 && zmem[rspec + 2].cint >= 10 * 65536);
    if (l_fin && r_fin) return 2;
    if (l_fin && !r_fin) return 3;
    if (!l_fin && r_fin) return 1;
    return 0;
}

/* Capture the current horizontal paragraph right before linebreak() runs. */
static inline void hjfy_docx_capture_current_par(void) {
    if (!hjfy_docx_enabled() || outputactive) return;
    if (curlist.headfield == curlist.tailfield) return;
    /* Skip micro-\hsize scratch paragraphs (e.g. soul.sty `\hsize1sp` syllable breaker,
     * where zeqtb[29906] == hsize): prepending an anchor whatsit alters line breaking
     * inside `\SOUL@doword` and triggers `! Package soul Error: Reconstruction failed`. */
    if (zeqtb[29906].cint <= 65536) return;

    char env_name[64], macro_chain[256];
    char nfss_fam[32], nfss_ser[32], nfss_shp[32];
    uint8_t list_depth;
    if (nestptr >= 0 && nestptr < 64
        && hjfy_docx_par_ctx[nestptr].valid
        && hjfy_docx_par_ctx[nestptr].head == curlist.headfield) {
        memcpy(env_name, hjfy_docx_par_ctx[nestptr].env_name, sizeof(env_name));
        list_depth = hjfy_docx_par_ctx[nestptr].list_depth;
        hjfy_docx_par_ctx[nestptr].valid = 0;
    } else {
        hjfy_read_nfss_macro("@currenvir", env_name, sizeof(env_name));
        list_depth = hjfy_docx_read_list_depth();
    }
    size_t chain_len = hjfy_docx_collect_semantic_macros(macro_chain, sizeof(macro_chain));
    hjfy_read_nfss_macro("f@family", nfss_fam, sizeof(nfss_fam));
    hjfy_read_nfss_macro("f@series", nfss_ser, sizeof(nfss_ser));
    hjfy_read_nfss_macro("f@shape", nfss_shp, sizeof(nfss_shp));

    internalfontnumber f = zeqtb[27689].hh.v.RH;
    scaled fsize = (f > 0) ? fontsize[f] : (10 * 65536);
    uint8_t par_align = hjfy_docx_detect_par_align();

    uint32_t par_id = hjfy_docx_begin_par(
        env_name, strlen(env_name),
        macro_chain, chain_len,
        fsize,
        list_depth,
        0,
        par_align
    );
    if (par_id == 0) return;

    int in_inline_math = 0;
    hjfy_docx_walk_hlist_nodes(
        par_id,
        zmem[curlist.headfield].hh.v.RH,
        nfss_fam, nfss_ser, nfss_shp,
        &in_inline_math,
        0, 0,
        0,
        0
    );
    hjfy_docx_end_par(par_id);

    /* Prepend zero-width anchor so it rides the first broken line to pdfshipout(). */
    hjfy_docx_prepend_anchor(curlist.headfield, HJFY_DOCX_ANCHOR_PAR, par_id);
}

/* Detect alignment (0=Left, 1=Center, 2=Right) from leading/trailing stretchable glue in a table cell. */
static inline uint8_t hjfy_docx_detect_cell_align(halfword head) {
    int lead_fil = 0, trail_fil = 0;
    halfword p = head;
    /* Check leading glues */
    while (p != -268435455L && p < himemmin && zmem[p].hh.b0 == 10) {
        halfword spec = zmem[p + 1].hh.v.LH;
        if (spec != -268435455L && zmem[spec].hh.b0 >= 1 && zmem[spec + 2].cint > 0) {
            lead_fil = 1;
            break;
        }
        p = zmem[p].hh.v.RH;
    }
    /* Check trailing glue */
    halfword last_node = -268435455L;
    p = head;
    while (p != -268435455L) {
        last_node = p;
        p = zmem[p].hh.v.RH;
    }
    if (last_node != -268435455L && last_node < himemmin && zmem[last_node].hh.b0 == 10) {
        halfword spec = zmem[last_node + 1].hh.v.LH;
        if (spec != -268435455L && zmem[spec].hh.b0 >= 1 && zmem[spec + 2].cint > 0) {
            trail_fil = 1;
        }
    }
    if (lead_fil && trail_fil) return 1; /* Center */
    if (lead_fil && !trail_fil) return 2; /* Right */
    return 0; /* Left */
}

/* Collect block anchors inside a table cell (for p{} columns or nested tables/math).
 * Never descend into real inline math (`math_node` before..after that actually holds an
 * `ANCHOR_MATH`): inner `\substack`/`bmatrix` `\halign` anchors belong to the enclosing
 * `ANCHOR_MATH` AST (`MathNode::TableRef`), not directly to the outer cell.
 * HOWEVER, DO descend into LaTeX layout-wrapper `$\vcenter{...}$` math nodes that have
 * NO `ANCHOR_MATH` (skipped by `hjfy_docx_mlist_is_layout_wrapper`), which wrap `\makecell`,
 * `\multirowcell`, `\begin{tabular}[c]`, and `\parbox[c]` inside table/author cells! */
static inline int hjfy_docx_collect_cell_anchors_rec(
    uint32_t tbl_id,
    halfword p,
    int *inner_tbl_depth,
    int depth
) {
    if (depth > 16) return 0;
    int found = 0;
    int math_depth = 0;
    uint8_t math_skip_stack[16];
    int skip_count = 0;
    while (p != -268435455L) {
        if (p < himemmin) {
            quarterword t = zmem[p].hh.b0;
            if (t == 9) { /* math_node: subtype 0 = before, 1 = after */
                quarterword sub = zmem[p].hh.b1;
                if (sub == 0) {
                    halfword nxt = zmem[p].hh.v.RH;
                    uint8_t should_skip = (nxt != -268435455L && nxt < himemmin
                        && HJFY_NODE_IS_DOCX_ANCHOR(nxt)
                        && HJFY_DOCX_ANCHOR_KIND(nxt) == HJFY_DOCX_ANCHOR_MATH) ? 1 : 0;
                    if (math_depth < 16) {
                        math_skip_stack[math_depth] = should_skip;
                    }
                    math_depth++;
                    if (should_skip) skip_count++;
                } else if (sub == 1 && math_depth > 0) {
                    math_depth--;
                    if (math_depth < 16 && math_skip_stack[math_depth]) {
                        if (skip_count > 0) skip_count--;
                    }
                }
            } else if (skip_count == 0) {
                if (HJFY_NODE_IS_DOCX_ANCHOR(p)) {
                    uint8_t k = HJFY_DOCX_ANCHOR_KIND(p);
                    uint32_t h = HJFY_DOCX_ANCHOR_HANDLE(p);
                    if (k == HJFY_DOCX_ANCHOR_TABLE_END) {
                        if (*inner_tbl_depth > 0) (*inner_tbl_depth)--;
                    } else if (k == HJFY_DOCX_ANCHOR_TABLE_START) {
                        if (*inner_tbl_depth == 0) {
                            hjfy_docx_table_cell_add_block(tbl_id, k, h);
                            found++;
                        }
                        (*inner_tbl_depth)++;
                    } else if (k == HJFY_DOCX_ANCHOR_PAR && *inner_tbl_depth == 0) {
                        hjfy_docx_table_cell_add_block(tbl_id, k, h);
                        found++;
                    }
                } else if (t == 0 || t == 1) {
                    found += hjfy_docx_collect_cell_anchors_rec(
                        tbl_id, zmem[p + 5].hh.v.RH, inner_tbl_depth, depth + 1
                    );
                }
            }
        }
        p = zmem[p].hh.v.RH;
    }
    return found;
}

static inline int hjfy_docx_collect_cell_anchors(uint32_t tbl_id, halfword p, int depth) {
    int inner_tbl_depth = 0;
    return hjfy_docx_collect_cell_anchors_rec(tbl_id, p, &inner_tbl_depth, depth);
}

/* Check if a node (rule_node or small vbox wrapping a rule_node, e.g. booktabs) represents a horizontal rule. */
static inline scaled hjfy_docx_node_rule_height(halfword q) {
    if (q == -268435455L || q >= himemmin) return 0;
    quarterword t = zmem[q].hh.b0;
    if (t == 2) { /* rule_node */
        scaled h = zmem[q + 3].cint;
        scaled d = zmem[q + 2].cint;
        if (h == -1073741824L) h = 26214; /* default_rule 0.4pt */
        if (d == -1073741824L) d = 0;
        return (h + d > 0) ? (h + d) : 26214;
    }
    if (t == 1) { /* vlist_node e.g. \toprule / \midrule / \bottomrule */
        halfword inner = zmem[q + 5].hh.v.RH;
        while (inner != -268435455L) {
            if (inner < himemmin && zmem[inner].hh.b0 == 2) {
                return hjfy_docx_node_rule_height(inner);
            }
            inner = zmem[inner].hh.v.RH;
        }
    }
    return 0;
}

/* Capture a complete \halign table right at the top of finalign() before unset_nodes lose span counts. */
static inline uint32_t hjfy_docx_capture_halign(void) {
    if (!hjfy_docx_enabled() || outputactive) return 0;
    if (curlist.modefield != -1) return 0; /* Only capture horizontal alignments (\halign) */

    char env_name[64];
    hjfy_read_nfss_macro("@currenvir", env_name, sizeof(env_name));
    uint8_t is_math_align = (nestptr > 0 && nest[nestptr - 1].modefield == 209) ? 1 : 0;

    /* Count rows, max cells per row, and horizontal rules first.
     * Skip degenerate 0-row alignments and inline \oalign/\ooalign accent stacks
     * (1-column, 0-rule alignments built inside horizontal paragraph mode, e.g. \c{C}, \c{c}). */
    int row_count = 0;
    int max_cells = 0;
    int has_rules = 0;
    halfword scan = zmem[curlist.headfield].hh.v.RH;
    while (scan != -268435455L) {
        if (scan < himemmin) {
            if (zmem[scan].hh.b0 == 13) {
                row_count++;
                int cols_in_row = 0;
                halfword lg = zmem[scan + 5].hh.v.RH;
                halfword cr = (lg != -268435455L) ? zmem[lg].hh.v.RH : -268435455L;
                while (cr != -268435455L) {
                    if (cr < himemmin && zmem[cr].hh.b0 == 13) cols_in_row++;
                    halfword ng = zmem[cr].hh.v.RH;
                    cr = (ng != -268435455L) ? zmem[ng].hh.v.RH : -268435455L;
                }
                if (cols_in_row > max_cells) max_cells = cols_in_row;
            } else if (hjfy_docx_node_rule_height(scan) > 0) {
                has_rules = 1;
            }
        }
        scan = zmem[scan].hh.v.RH;
    }
    if (row_count == 0) return 0;

    /* Skip TeX's internal 2-row 1-col `\ialign` used by `\underbrace` / `\overbrace`
     * (one math row + one OMX `\upbracefill`/`\downbracefill` row) so the outer math
     * expression stays intact and `hjfy_docx_walk_math_field` emits native OMML `groupChr`. */
    if (!has_rules && row_count == 2 && max_cells <= 1) {
        if (hjfy_docx_box_bracefill_kind(zmem[curlist.headfield].hh.v.RH, 0) != 0) {
            return 0;
        }
    }

    if (!is_math_align && !has_rules && max_cells <= 1 && row_count <= 2) {
        /* Count total text chars in this tiny 1-col alignment to distinguish inline
         * \oalign/\ooalign accent stacks (\c{C}, \c{c}, \d{a}: <= 3 chars) from real
         * 1-col author blocks (\author{Tao Dong, Jia Yu, ...}: dozens of chars). */
        char probe[32];
        probe[0] = '\0';
        size_t probe_len = 0;
        halfword sp = zmem[curlist.headfield].hh.v.RH;
        while (sp != -268435455L && probe_len < 16) {
            if (sp < himemmin && zmem[sp].hh.b0 == 13) {
                hjfy_docx_extract_box_text_rec(zmem[sp + 5].hh.v.RH, probe, &probe_len, sizeof(probe), 0);
            }
            sp = zmem[sp].hh.v.RH;
        }
        if (probe_len <= 3) {
            return 0;
        }
    }

    uint32_t tbl_id = hjfy_docx_table_begin(env_name, strlen(env_name), is_math_align);
    if (tbl_id == 0) return 0;

    char nfss_fam[32], nfss_ser[32], nfss_shp[32];
    hjfy_read_nfss_macro("f@family", nfss_fam, sizeof(nfss_fam));
    hjfy_read_nfss_macro("f@series", nfss_ser, sizeof(nfss_ser));
    hjfy_read_nfss_macro("f@shape", nfss_shp, sizeof(nfss_shp));
    internalfontnumber curf = zeqtb[27689].hh.v.RH;
    scaled fsize = (curf > 0) ? fontsize[curf] : (10 * 65536);

    halfword q = zmem[curlist.headfield].hh.v.RH;
    while (q != -268435455L) {
        if (q < himemmin) {
            if (zmem[q].hh.b0 == 13) { /* row unset_node */
                hjfy_docx_table_row_begin(tbl_id);
                halfword lead_glue = zmem[q + 5].hh.v.RH;
                halfword r = (lead_glue != -268435455L) ? zmem[lead_glue].hh.v.RH : -268435455L;
                while (r != -268435455L) {
                    if (r < himemmin && zmem[r].hh.b0 == 13) {
                        uint16_t colspan = (uint16_t)(zmem[r].hh.b1 + 1);
                        halfword cell_head = zmem[r + 5].hh.v.RH;
                        uint8_t align = hjfy_docx_detect_cell_align(cell_head);
                        hjfy_docx_table_cell_begin(tbl_id, colspan, align);
                        /* First look for nested p{} paragraph / nested table anchors */
                        int nested = hjfy_docx_collect_cell_anchors(tbl_id, cell_head, 0);
                        if (nested == 0 && cell_head != -268435455L) {
                            /* Standard l/c/r restricted horizontal cell */
                            uint32_t cell_par = hjfy_docx_begin_par(
                                env_name, strlen(env_name), "", 0, fsize, 0, 1, 0
                            );
                            if (cell_par != 0) {
                                int in_m = 0;
                                hjfy_docx_walk_hlist_nodes(
                                    cell_par, cell_head, nfss_fam, nfss_ser, nfss_shp, &in_m, 0, 0, 0, 0
                                );
                                hjfy_docx_end_par(cell_par);
                                hjfy_docx_table_cell_add_block(tbl_id, HJFY_DOCX_ANCHOR_PAR, cell_par);
                            }
                        }
                    }
                    /* Skip tabskip glue to reach the next cell unset_node */
                    halfword next_glue = zmem[r].hh.v.RH;
                    r = (next_glue != -268435455L) ? zmem[next_glue].hh.v.RH : -268435455L;
                }
            } else {
                scaled rule_h = hjfy_docx_node_rule_height(q);
                if (rule_h > 0) {
                    hjfy_docx_table_rule(tbl_id, rule_h);
                }
            }
        }
        q = zmem[q].hh.v.RH;
    }

    return tbl_id;
}

/* Check if a box subtree contains any DOCX anchor (or image node). */
static inline int hjfy_docx_subtree_has_anchor(halfword p, int depth) {
    if (depth > 16) return 0;
    while (p != -268435455L) {
        if (p < himemmin) {
            if (HJFY_NODE_IS_DOCX_ANCHOR(p)) return 1;
            quarterword t = zmem[p].hh.b0;
            if (t == 8 && (zmem[p].hh.b1 == 14
                || (zmem[p].hh.b1 == 12 && hjfy_docx_resolve_xform_image(zmem[p + 4].hh.v.LH) != 0))) return 1;
            if ((t == 0 || t == 1) && hjfy_docx_subtree_has_anchor(zmem[p + 5].hh.v.RH, depth + 1)) {
                return 1;
            }
        }
        p = zmem[p].hh.v.RH;
    }
    return 0;
}

/* Check if an anchor-free hbox looks like a single-line caption (e.g. LaTeX \@makecaption
 * puts single-line captions in `\hbox to \hsize{\hfil #1: #2\hfil}` without calling linebreak).
 * Reject wrapped body-text lines like "Fig. 3, a future touchdown..." by requiring a genuine
 * caption delimiter ('.', ':', or end-of-line after the figure/table number). */
static inline int hjfy_docx_is_caption_hbox(halfword hlist) {
    /* Standard LaTeX single-line \@makecaption puts `\hfil #1: #2\hfil` (centered).
     * Reject left-aligned/justified wrapped prose lines (e.g. "Fig. 9. The model...")
     * that happen to begin with "Fig. N." after a line break inside a paragraph. */
    if (hjfy_docx_detect_cell_align(hlist) != 1) return 0;
    char txt[128];
    txt[0] = '\0';
    size_t pos = 0;
    hjfy_docx_extract_box_text_rec(hlist, txt, &pos, sizeof(txt), 0);
    if (pos < 4) return 0;
    while (pos > 0 && txt[pos - 1] == ' ') pos--;
    if (pos == 0 || txt[pos - 1] == '-') return 0;
    const char *s = txt;
    while (*s == ' ') s++;
    /* CJK captions: 图 / 表 */
    if (strncmp(s, "\xE5\x9B\xBE", 3) == 0 || strncmp(s, "\xE8\xA1\xA8", 3) == 0) {
        return 1;
    }
    const char *rest = NULL;
    if (strncmp(s, "Figure", 6) == 0) rest = s + 6;
    else if (strncmp(s, "Table", 5) == 0) rest = s + 5;
    else if (strncmp(s, "TABLE", 5) == 0) rest = s + 5;
    else if (strncmp(s, "Fig.", 4) == 0) rest = s + 4;
    else if (strncmp(s, "Tab.", 4) == 0) rest = s + 4;
    else return 0;
    while (*rest == ' ') rest++;
    /* Consume figure/table number (digits, dots, Roman numerals) */
    const char *num_start = rest;
    while ((*rest >= '0' && *rest <= '9') || *rest == 'I' || *rest == 'V' || *rest == 'X' || *rest == '.') {
        rest++;
    }
    if (rest == num_start) return 0;
    /* Genuine caption header ends the label with ':', '.', or end-of-line (e.g. "TABLE I"),
     * never a prose comma ("Fig. 3,") or prose verb ("Fig. 7 compares"). */
    if (*rest == ':' || *rest == '\0' || *(rest - 1) == '.') {
        return 1;
    }
    return 0;
}

/* Walk finalized page box at pdfshipout(p, true) to commit surviving semantic anchors. */
static inline void hjfy_docx_walk_shipout_rec(halfword p, scaled enclosing_w, scaled enclosing_h, int depth) {
    if (depth > 48) return;
    while (p != -268435455L) {
        if (p < himemmin) {
            if (HJFY_NODE_IS_DOCX_ANCHOR(p)) {
                hjfy_docx_shipout_commit_anchor(
                    HJFY_DOCX_ANCHOR_KIND(p),
                    HJFY_DOCX_ANCHOR_HANDLE(p)
                );
            } else {
                quarterword t = zmem[p].hh.b0;
                if (t == 0) { /* hlist_node */
                    halfword inner = zmem[p + 5].hh.v.RH;
                    if (inner != -268435455L && !hjfy_docx_subtree_has_anchor(inner, 0)
                        && hjfy_docx_is_caption_hbox(inner)) {
                        uint32_t cap_id = hjfy_docx_begin_par("figure", 6, "@makecaption", 12, 10 * 65536, 0, 0, 0);
                        if (cap_id != 0) {
                            int in_m = 0;
                            hjfy_docx_walk_hlist_nodes(cap_id, inner, "", "", "", &in_m, 0, 0, 0, 0);
                            hjfy_docx_end_par(cap_id);
                            hjfy_docx_shipout_commit_anchor(HJFY_DOCX_ANCHOR_PAR, cap_id);
                        }
                    } else {
                        scaled bw = zmem[p + 1].cint;
                        scaled bh = zmem[p + 3].cint + zmem[p + 2].cint;
                        scaled next_w = enclosing_w;
                        scaled next_h = enclosing_h;
                        if (bw > 4 * 65536 && (next_w <= 0 || bw < next_w)) {
                            next_w = bw;
                            next_h = bh;
                        }
                        hjfy_docx_walk_shipout_rec(inner, next_w, next_h, depth + 1);
                    }
                } else if (t == 1) { /* vlist_node */
                    hjfy_docx_walk_shipout_rec(zmem[p + 5].hh.v.RH, enclosing_w, enclosing_h, depth + 1);
                } else if (t == 8 && zmem[p].hh.b1 == 19) { /* vertical-mode pdf_dest_node (\section, \bibitem, \caption) */
                    if (zmem[p + 5].hh.b1 > 0) {
                        char dname[256];
                        size_t n = hjfy_docx_read_token_list(zmem[p + 5].hh.v.RH, dname, sizeof(dname));
                        if (n > 0) {
                            hjfy_docx_shipout_push_dest(dname, n);
                        }
                    }
                } else if (t == 8 && (zmem[p].hh.b1 == 14 || zmem[p].hh.b1 == 12)) { /* standalone pdf_refximage_node or clipped pdf_refxform_node */
                    integer objnum = (zmem[p].hh.b1 == 14)
                        ? zmem[p + 4].hh.v.LH
                        : hjfy_docx_resolve_xform_image(zmem[p + 4].hh.v.LH);
                    if (objnum != 0) {
                        scaled w = zmem[p + 1].cint;
                        scaled h = zmem[p + 3].cint + zmem[p + 2].cint;
                        if (enclosing_w > 0 && enclosing_w < w) {
                            if (enclosing_h > 0 && enclosing_h < h) {
                                h = enclosing_h;
                            } else if (w > 0 && h > 0) {
                                h = (scaled)(((int64_t)h * (int64_t)enclosing_w) / (int64_t)w);
                            }
                            w = enclosing_w;
                        }
                        uint32_t img_id = hjfy_docx_get_or_register_image(objnum, w, h);
                        if (img_id != 0) {
                            hjfy_docx_shipout_commit_anchor(HJFY_DOCX_ANCHOR_IMAGE, img_id);
                        }
                    }
                }
            }
        }
        p = zmem[p].hh.v.RH;
    }
}

/* Helper to check if two TeX control sequences share the exact same eqtb definition. */
static inline int hjfy_docx_cs_equals(const char *a, size_t alen, const char *b, size_t blen) {
    integer start = last + 1;
    if (start + (integer)alen + 4 >= bufsize || start + (integer)blen + 4 >= bufsize) {
        return 0;
    }
    for (size_t i = 0; i < alen; ++i) buffer[start + (integer)i] = (ASCIIcode)(unsigned char)a[i];
    halfword csa = idlookup(start, (integer)alen);
    for (size_t i = 0; i < blen; ++i) buffer[start + (integer)i] = (ASCIIcode)(unsigned char)b[i];
    halfword csb = idlookup(start, (integer)blen);
    if (csa != 0 && csa != 15524 && csb != 0 && csb != 15524) {
        return zeqtb[csa].hh.b0 == zeqtb[csb].hh.b0
            && zeqtb[csa].hh.v.RH == zeqtb[csb].hh.v.RH;
    }
    return 0;
}

/* Read a TeX dimen register by control sequence name (e.g. "columnwidth", "textwidth"). */
static inline scaled hjfy_docx_read_dimen_cs(const char *name, size_t nlen) {
    integer start = last + 1;
    if (start + (integer)nlen + 4 >= bufsize) return 0;
    for (size_t i = 0; i < nlen; ++i) buffer[start + (integer)i] = (ASCIIcode)(unsigned char)name[i];
    halfword cs = idlookup(start, (integer)nlen);
    if (cs == 0 || cs == 15524) return 0;
    /* Both primitive dimens (\hsize) and \dimendef registers (\columnwidth, \textwidth)
     * use assign_dimen (cmd=74) with RH pointing directly into zeqtb[]. */
    if (zeqtb[cs].hh.b0 == 74) {
        halfword idx = zeqtb[cs].hh.v.RH;
        if (idx >= 29900 && idx <= 30200) {
            return zeqtb[idx].cint;
        }
    }
    return 0;
}

/* Check LaTeX2e's `\if@twocolumn` == `\iftrue`, REVTeX4's `\twocolumn@sw`,
 * or universal column geometry (`\columnwidth < 0.6 * \textwidth`). */
static inline int hjfy_docx_is_latex_twocolumn(void) {
    boolean saved_no_new = nonewcontrolsequence;
    nonewcontrolsequence = true;
    int is_two = hjfy_docx_cs_equals("if@twocolumn", 12, "iftrue", 6)
              || hjfy_docx_cs_equals("twocolumn@sw", 12, "@firstoftwo", 11);
    if (!is_two) {
        scaled colw = hjfy_docx_read_dimen_cs("columnwidth", 11);
        scaled txtw = hjfy_docx_read_dimen_cs("textwidth", 9);
        if (txtw > 360 * 65536 && colw > 120 * 65536 && (int64_t)colw * 10 < (int64_t)txtw * 6) {
            is_two = 1;
        }
    }
    nonewcontrolsequence = saved_no_new;
    return is_two;
}

/* Check whether an insert class number matches LaTeX's `\footins` register. */
static inline int hjfy_docx_is_footins_class(uint8_t cls) {
    boolean saved_no_new = nonewcontrolsequence;
    nonewcontrolsequence = true;
    integer start = last + 1;
    int match = 0;
    if (start + 12 < bufsize) {
        static const char fname[7] = {'f','o','o','t','i','n','s'};
        for (int i = 0; i < 7; ++i) buffer[start + i] = (ASCIIcode)(unsigned char)fname[i];
        halfword cs = idlookup(start, 7);
        if (cs != 0 && cs != 15524 && zeqtb[cs].hh.b0 == 68) { /* char_given (\chardef) */
            match = (zeqtb[cs].hh.v.RH == (halfword)cls);
        }
    }
    nonewcontrolsequence = saved_no_new;
    return match;
}

/* Capture vertical-mode `\insert\footins{...}` (`\thanks`, `\footnotetext`, `\blfootnote`,
 * AAAI copyright notices) as custom-mark Word footnotes so they never leak inline into
 * Section 1 Introduction when TeX ships `\box\footins` between columns. */
static inline void hjfy_docx_on_insert_node(halfword ins, integer mode) {
    if (!hjfy_docx_enabled() || outputactive) return;
    if (mode != 1 && mode != -1) return; /* Horizontal-mode \footnote is handled in walk_hlist_nodes */
    if (ins == -268435455L || ins >= himemmin || zmem[ins].hh.b0 != 3) return;
    if (!hjfy_docx_is_footins_class(zmem[ins].hh.b1)) return;
    uint32_t fn_pars[32];
    size_t fn_cnt = 0;
    int has_non_par = 0;
    hjfy_docx_collect_anchors_in_list(zmem[ins + 4].hh.v.LH, fn_pars, &fn_cnt, 32, &has_non_par, 0);
    if (fn_cnt > 0 && !has_non_par) {
        uint32_t fn_id = hjfy_docx_register_vmode_footnote(fn_pars, fn_cnt);
        if (fn_id != 0) {
            halfword anchor = hjfy_docx_make_anchor_node(HJFY_DOCX_ANCHOR_FOOTNOTE, fn_id);
            zmem[anchor].hh.v.RH = zmem[ins].hh.v.RH;
            zmem[ins].hh.v.RH = anchor;
            if (curlist.tailfield == ins) {
                curlist.tailfield = anchor;
            }
        }
    }
}

static inline void hjfy_docx_on_shipout(halfword box) {
    if (!hjfy_docx_enabled() || box == -268435455L || box >= himemmin) return;
    if (hjfy_docx_is_latex_twocolumn()) {
        hjfy_docx_set_two_column(1);
    }
    hjfy_docx_walk_shipout_rec(zmem[box + 5].hh.v.RH, 0, 0, 0);
}

static inline void hjfy_docx_notify_pdf_file(strnumber fn) {
    if (!hjfy_docx_enabled() || fn <= 0 || fn >= strptr) return;
    poolpointer a = strstart[fn];
    poolpointer b = strstart[fn + 1];
    if (b > a) {
        hjfy_docx_notify_pdf_output((const char *)&strpool[a], (size_t)(b - a));
    }
}

#endif /* HJFY_CJK */
#endif /* HJFY_PDFTEX_HOOKS_H */
