/* hjfy_pdftex_entry.c: Entry point for hjfy-pdflatex wrapping pdfTeX 1.40.29.
 *
 * Renames texmfmp.c's main() to hjfy_pdftex_main() so the Rust CLI can parse
 * --cjk-* flags, configure TEXMFCNF, initialize hjfy-cjk-core, and invoke
 * pdfTeX with standard pdflatex arguments.
 */

#define EXTERN /* Instantiate data from pdftexd.h here. */
#define DLLPROC dllpdftexmain

#include <pdftexd.h>

#define main hjfy_pdftex_main
#include <lib/texmfmp.c>
#undef main
