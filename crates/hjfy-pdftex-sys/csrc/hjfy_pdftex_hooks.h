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
#define HJFY_NODE_FACE_ID(p)     ((uint16_t)(((uint32_t)zmem[(p) + 4].hh.v.RH) >> 17))
#define HJFY_NODE_FAKE_SLANT(p)  ((uint8_t)((((uint32_t)zmem[(p) + 4].hh.v.RH) >> 16) & 1u))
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

    halfword p = getnode(HJFY_CJK_NODE_SIZE);
    zmem[p].hh.b0 = 8; /* whatsit_node */
    zmem[p].hh.b1 = HJFY_CJK_WHATSIT_SUBTYPE;
    zmem[p].hh.v.RH = -268435455L;
    zmem[p + 1].cint = shaped.width_sp;
    zmem[p + 2].cint = shaped.height_sp;
    zmem[p + 3].cint = shaped.depth_sp;
    zmem[p + 4].hh.v.LH = (halfword)cp;
    zmem[p + 4].hh.v.RH = (halfword)(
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

#endif /* HJFY_CJK */
#endif /* HJFY_PDFTEX_HOOKS_H */
