/* hjfy_fmt_probe.c: Lightweight zlib & isolated kpathsea helpers for probing
 * host `pdflatex.fmt` compatibility before launching `hjfy_pdftex_main()`.
 */

#include <stdlib.h>
#include <string.h>
#include <zlib.h>
#include <kpathsea/kpathsea.h>

/* Inflates up to `out_cap` uncompressed bytes from the prefix of a gzip stream.
 * Returns the number of bytes written into `out`, or -1 on error.
 */
int hjfy_zlib_inflate_prefix(const unsigned char *in, size_t in_len,
                             unsigned char *out, size_t out_cap) {
    if (!in || !out || in_len == 0 || out_cap == 0) {
        return -1;
    }
    z_stream strm;
    memset(&strm, 0, sizeof(strm));
    strm.next_in = (Bytef *)in;
    strm.avail_in = (uInt)(in_len > 0x7fffffffUL ? 0x7fffffffUL : in_len);
    strm.next_out = (Bytef *)out;
    strm.avail_out = (uInt)(out_cap > 0x7fffffffUL ? 0x7fffffffUL : out_cap);

    /* 16 + MAX_WBITS enables gzip header decoding. */
    if (inflateInit2(&strm, 16 + MAX_WBITS) != Z_OK) {
        return -1;
    }
    int ret = inflate(&strm, Z_SYNC_FLUSH);
    int written = (int)(out_cap - strm.avail_out);
    inflateEnd(&strm);
    if (ret != Z_OK && ret != Z_STREAM_END && ret != Z_BUF_ERROR) {
        return -1;
    }
    return written;
}

/* Opens an isolated kpathsea instance (independent of global `kpse_def`). */
void *hjfy_kpse_open(const char *argv0, const char *progname) {
    kpathsea kpse = kpathsea_new();
    if (!kpse) {
        return NULL;
    }
    kpathsea_set_program_name(kpse,
                              argv0 ? argv0 : "pdflatex",
                              progname ? progname : "pdflatex");
    return (void *)kpse;
}

/* Finds a format (`is_fmt != 0`) or TeX input (`is_fmt == 0`) file without
 * invoking `mktexfmt` / `mktextex` (`must_exist = 0`).
 * Caller must free the returned string with `hjfy_kpse_free_str()`.
 */
char *hjfy_kpse_find_file(void *handle, const char *name, int is_fmt) {
    if (!handle || !name) {
        return NULL;
    }
    kpathsea kpse = (kpathsea)handle;
    kpse_file_format_type fmt = is_fmt ? kpse_fmt_format : kpse_tex_format;
    return kpathsea_find_file(kpse, name, fmt, 0);
}

/* Expands a kpathsea variable (e.g. `TEXMFROOT`). Caller must free with
 * `hjfy_kpse_free_str()`.
 */
char *hjfy_kpse_var_value(void *handle, const char *var) {
    if (!handle || !var) {
        return NULL;
    }
    return kpathsea_var_value((kpathsea)handle, var);
}

void hjfy_kpse_close(void *handle) {
    if (handle) {
        kpathsea_finish((kpathsea)handle);
    }
}

void hjfy_kpse_free_str(char *s) {
    free(s);
}
