# hjfy-latex (`hjfy-pdflatex`)

A drop-in `pdflatex` replacement with **native CJK (Chinese / Japanese / Korean) typesetting support**, built by pairing **TeX Live 2026 `pdfTeX 1.40.29`** with a **Rust CJK & OpenType/PDF-subsetting core**.

## Why?

Most academic LaTeX papers (95%+ on arXiv) are authored for `pdflatex`. Switching to `xelatex`/`lualatex` + `ctex`/`fontspec` to compile translated Chinese papers introduces endless driver, primitive, font-encoding, and macro-collision failures (`[pdftex]`, `microtype`, `listings`, `\pdfinfo`, `\pdfximage`, `px` units, `T1`/`Type1` vs `TU`, `acmart`, `breakurl`, etc.).

`hjfy-pdflatex` keeps **100% of original `pdfTeX 1.40.29` behavior** and adds native CJK support at the engine level — **with zero `.tex` preamble injection** (`ctex`/`xeCJK`/`fontspec` are not needed) and **direct binary compatibility with the host TeX Live `pdflatex.fmt`**.

## Features

- **Zero source intrusion**: Compiles translated `.tex` files directly with standard `pdflatex` flags (`-halt-on-error`, `-file-line-error`, `-interaction=nonstopmode`, etc.).
- **Selective CJK UTF-8 interception**: Decodes CJK Ideographs (BMP + Ext A–H), Hiragana, Katakana, Hangul, CJK punctuation, and Fullwidth forms into atomic tokens (`catcode 12`), while leaving ASCII and non-CJK UTF-8 (`é`, `ü`, `—`, `±`, Cyrillic, `\DeclareUnicodeCharacter`) untouched on the original 8-bit `utf8.def` / `T1` / `OT1` path.
- **Automatic font & NFSS style mapping**: Inherits exact scaled TeX font sizes and LaTeX NFSS family/series/shape (`\textbf`, `\textit`, `\textsf`, `\texttt`) automatically. Auto-discovers Noto CJK, TeX Live Fandol, and OS fallback fonts (including Korean/rare glyph fallbacks).
- **CJK typography**: Automatic CJK line-breaking with kinsoku rules (避头尾禁则) and CJK–Latin/math spacing glue.
- **Compact PDF CID Type0 embedding**: Sequential glyph subsetting (`subsetter`) for both CFF OpenType (`/CIDFontType0C`) and TrueType (`/FontFile2`), `/ToUnicode` CMap (including Ext-B surrogate pairs), and automatic UTF-16BE encoding for `hyperref` Chinese PDF bookmarks.
- **Native `pdfTeX` ecosystem compatibility**: `microtype` (protrusion + expansion), `[pdftex]` drivers, `listings` with CJK comments/strings, `\pdfinfo`, `\pdfminorversion`, `\pdfximage`, and `px` units work out of the box.

## Prerequisites

- **TeX Live 2026** (or compatible `texmf-dist` + `pdflatex.fmt` on `PATH` / `/usr/local/texlive/2026`)
- **Rust toolchain** (edition 2024) + C/C++ compiler (`clang` / `gcc`)
- Optional for verification: `qpdf`, `pdftotext`, `pdfinfo`

## Build

```bash
# 1. Fetch TeX Live 2026 source and build baseline pdfTeX static libraries (one-time)
./scripts/sync-pdftex-src.sh

# 2. Build release binary
cargo build --release --bin hjfy-pdflatex

# 3. Run unit tests and end-to-end LaTeX -> PDF tests
cargo test --workspace
```

The compiled binary is at `target/release/hjfy-pdflatex`.

## Cross-Compiling for Linux (`x86_64-unknown-linux-gnu`) from macOS

You can cross-compile a Linux `x86_64` release binary directly on macOS using **Zig** (`zig cc` / `zig c++` / `zig ar` / `zig ranlib`), without needing Docker or a Linux VM:

```bash
# 1. Install prerequisites (one-time)
brew install zig
rustup target add x86_64-unknown-linux-gnu

# 2. Ensure TeX Live 2026 source is extracted in tmp/texlive-20260301-source
./scripts/sync-pdftex-src.sh

# 3. Cross-compile TeX Live static support libraries + Linux release binary
./scripts/build-linux-x86_64.sh
```

The resulting ELF binary is written to:
`target/x86_64-unknown-linux-gnu/release/hjfy-pdflatex`

### Notes on Linux Cross-Compilation

- **Caching**: `scripts/build-linux-x86_64.sh` caches the cross-compiled TeX Live static libraries (`libpdftex.a`, `libkpathsea.a`, `libxpdf.a`, `libpng.a`, `libz.a`, `libmd5.a`, `lib.a`) in `tmp/tl-build-x86_64-unknown-linux-gnu/`. Subsequent rebuilds after editing Rust or C hooks skip TeX Live's `configure`/`make` and finish in ~10–15 seconds.
- **Target glibc version**: By default the script uses `ZIG_LINUX_TARGET=x86_64-linux-gnu`. To target a specific older glibc (when supported by your Zig version), set `ZIG_LINUX_TARGET=x86_64-linux-gnu.2.31 ./scripts/build-linux-x86_64.sh`.
- **Host TeX Live on Linux**: On the target Linux machine, `hjfy-pdflatex` reuses the installed TeX Live `texmf-dist` and `pdflatex.fmt` via `kpsewhich` / `TEXMFCNF` just like on macOS.

## Usage

Use `hjfy-pdflatex` as a drop-in replacement for `pdflatex`:

```bash
hjfy-pdflatex -halt-on-error -file-line-error -interaction=nonstopmode main.tex
```

### Optional CJK Font & Language Configuration

All options can be passed via CLI flags or environment variables:

| CLI Flag | Environment Variable | Description |
|---|---|---|
| `--cjk-lang <lang>` | `HJFY_CJK_LANG` | `zh-Hans` (default), `zh-Hant`, `ja`, `ko` |
| `--cjk-scale <f64>` | `HJFY_CJK_SCALE` | Visual scale relative to Latin font size (default `0.92`) |
| `--cjk-serif <path>` | `HJFY_CJK_SERIF` | Regular serif CJK font (`.otf`/`.ttf`/`.ttc`) |
| `--cjk-serif-bold <path>` | `HJFY_CJK_SERIF_BOLD` | Bold serif CJK font |
| `--cjk-sans <path>` | `HJFY_CJK_SANS` | Regular sans-serif CJK font |
| `--cjk-sans-bold <path>` | `HJFY_CJK_SANS_BOLD` | Bold sans-serif CJK font |
| `--cjk-mono <path>` | `HJFY_CJK_MONO` | Monospace CJK font |
| `--cjk-italic <path>` | `HJFY_CJK_ITALIC` | Italic/Kaiti CJK font (otherwise uses FakeSlant) |



## License

GPL-2.0-or-later (matching upstream `pdfTeX`).
