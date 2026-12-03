# hjfy-pdflatex

**English** | [简体中文](README_zh.md)

[![CI](https://github.com/nwind/hjfy-pdflatex/actions/workflows/ci.yml/badge.svg)](https://github.com/nwind/hjfy-pdflatex/actions/workflows/ci.yml)
[![Release](https://github.com/nwind/hjfy-pdflatex/actions/workflows/release.yml/badge.svg)](https://github.com/nwind/hjfy-pdflatex/releases)
[![License: GPL-2.0-or-later](https://img.shields.io/badge/License-GPL--2.0--or--later-blue.svg)](LICENSE)

A drop-in `pdflatex` replacement with **native CJK (Chinese / Japanese / Korean) typesetting** and **structured LaTeX → Word (`.docx`) export**, built by extending **TeX Live 2026 `pdfTeX 1.40.29`** with a Rust engine core.

> `hjfy-pdflatex` is the production LaTeX compilation and conversion engine powering **[hjfy.top](https://hjfy.top)**, where it compiles and converts tens of thousands of real-world arXiv academic papers into CJK-typeset PDFs and editable Word documents.

---

## Why `hjfy-pdflatex`?

Over 95% of academic LaTeX papers (such as arXiv preprints, IEEEtran, ACM, NeurIPS, ICML, CVPR, and REVTeX templates) are written for `pdflatex`. When you translate or add Chinese, Japanese, or Korean text to these papers:

- Stock **`pdflatex`** fails on CJK UTF-8 characters out of the box.
- Switching to **`XeLaTeX` / `LuaLaTeX` + `ctex` / `fontspec`** frequently breaks existing paper templates due to `[pdftex]` driver options, `microtype`, `listings`, `\pdfinfo`, `\pdfximage`, `T1`/`Type1` vs `TU` font encodings, or macro collisions.

`hjfy-pdflatex` solves this at the engine level: it preserves **100% of `pdfTeX 1.40.29` behavior** and binary compatibility with your installed TeX Live `pdflatex.fmt`, while adding native CJK typography and editable `.docx` export — **without modifying a single line of your `.tex` preamble**.

| Capability | Stock `pdflatex` | `XeLaTeX` / `LuaLaTeX` + `ctex` | `hjfy-pdflatex` |
|---|---|---|---|
| Zero `.tex` preamble changes | Yes | No (`ctex`/`fontspec` required) | **Yes** |
| Native CJK UTF-8 typesetting | No | Yes | **Yes** |
| 100% `[pdftex]` / arXiv template compatibility | Yes | Often breaks | **Yes** |
| Direct LaTeX → editable Word (`.docx`) | No | No | **Yes** |
| Reuses host TeX Live `pdflatex.fmt` | Yes | Separate format | **Yes** |

---

## Key Features

### 1. Native CJK PDF Typesetting (Zero Source Intrusion)
- **Drop-in `pdflatex` CLI**: Accepts all standard `pdflatex` arguments (`-halt-on-error`, `-file-line-error`, `-interaction=nonstopmode`, `-output-directory`, `-jobname`, etc.).
- **Selective CJK UTF-8 handling**: Natively decodes CJK Ideographs (BMP + Ext A–H), Hiragana, Katakana, Hangul, CJK punctuation, and Fullwidth forms while leaving ASCII and non-CJK UTF-8 (`é`, `ü`, `—`, `±`, Cyrillic, `\DeclareUnicodeCharacter`) on stock `utf8.def` / `T1` / `OT1`.
- **Automatic font & style matching**: Automatically inherits TeX font sizes and LaTeX styles (`\textbf`, `\textit`, `\textsf`, `\texttt`), auto-discovering Noto CJK, TeX Live Fandol, and OS system fonts.
- **Professional CJK typography**: Automatic CJK line breaking with kinsoku rules (no orphan closing punctuation at line start / opening punctuation at line end) and CJK–Latin/math spacing glue.
- **Compact PDF output**: Subsets embedded CFF OpenType (`/CIDFontType0C`) and TrueType (`/FontFile2`) fonts with `/ToUnicode` CMap (full copy-paste & search) and UTF-16BE `hyperref` PDF bookmarks.

### 2. Structured LaTeX → Word (`.docx`) Export
- **Native editable Word equations (OMML)**: Converts inline and display math (including `amsmath` `align`, `gather`, `split`, matrices, fractions, roots, accents, and delimiters) into native Microsoft Word equations rather than static images.
- **Rich document fidelity**: Preserves section hierarchy, multi-column layouts, tables (with `multicolumn`/`multirow`/`booktabs`), footnotes, citations, and figures (including pure-Rust rasterization of vector PDF figures).
- **Automatic multi-pass & bibliography handling**: Automatically runs multiple passes and invokes `bibtex` / `biber` when needed so cross-references, citations, and table of contents converge cleanly.

---

## Prerequisites

`hjfy-pdflatex` is a single executable that reuses your system's existing TeX Live installation (`texmf-dist` packages and `pdflatex.fmt`).

- **TeX Live** (`pdflatex` / `kpsewhich` on your `PATH`):
  - On **TeX Live 2026**, `hjfy-pdflatex` directly reuses the system's `pdflatex.fmt`.
  - On **older TeX Live installations** (such as Debian/Ubuntu `apt` packages or TeX Live 2021–2025), `hjfy-pdflatex` automatically detects format version mismatches and builds a private cached `pdflatex.fmt` on first run (without touching your system `pdflatex`).
- **CJK fonts** (optional — automatically discovered from TeX Live Fandol, Noto CJK, or OS built-in fonts on macOS, Windows, and Linux).

---

## Installation

### Option 1: Download Prebuilt Binaries (Recommended)

Download the latest archive for your platform from the [GitHub Releases](https://github.com/nwind/hjfy-pdflatex/releases) page:

- **Linux**: `hjfy-pdflatex-<version>-linux-x86_64.tar.gz` / `linux-aarch64.tar.gz`
- **macOS**: `hjfy-pdflatex-<version>-macos-aarch64.tar.gz` (Apple Silicon) / `macos-x86_64.tar.gz` (Intel)
- **Windows**: `hjfy-pdflatex-<version>-windows-x86_64.zip`

Extract the archive and move `hjfy-pdflatex` (or `hjfy-pdflatex.exe`) to a directory in your `PATH`:

```bash
# Linux / macOS example
tar -xzf hjfy-pdflatex-*-linux-x86_64.tar.gz
sudo mv hjfy-pdflatex /usr/local/bin/

# Verify installation
hjfy-pdflatex --version
```

> **macOS note**: If Gatekeeper warns about an unsigned binary, allow it once with:
> `xattr -d com.apple.quarantine /usr/local/bin/hjfy-pdflatex`

### Option 2: Build from Source

Requires Rust (edition 2024), a C/C++ toolchain (`clang` / `gcc`, or MSYS2 `MINGW64` on Windows), `curl`, `tar`, and `make`.

```bash
git clone https://github.com/nwind/hjfy-pdflatex.git
cd hjfy-pdflatex

# 1. Download TeX Live 2026 source and build baseline static libraries (one-time)
./scripts/sync-pdftex-src.sh
# Tip: users in China can use a mirror for faster downloads:
# TL_SOURCE_URL=https://mirrors.tuna.tsinghua.edu.cn/CTAN/systems/texlive/Source/texlive-20260301-source.tar.xz ./scripts/sync-pdftex-src.sh

# 2. Build the release binary
cargo build --release --bin hjfy-pdflatex

# 3. (Optional) Run unit and end-to-end tests
cargo test --workspace
```

The compiled binary is at `target/release/hjfy-pdflatex` (`target/release/hjfy-pdflatex.exe` on Windows).

---

## Usage

### 1. Compile a LaTeX Paper (with Native CJK) to PDF

Use `hjfy-pdflatex` exactly like `pdflatex` — no `\usepackage{ctex}` or preamble edits needed:

```bash
hjfy-pdflatex main.tex

# Typical CI / non-interactive invocation
hjfy-pdflatex -halt-on-error -file-line-error -interaction=nonstopmode main.tex
```

Even a minimal standard LaTeX document works directly with Chinese, Japanese, or Korean text:

```latex
\documentclass{article}
\usepackage{amsmath}
\begin{document}
\section{简介 (Introduction)}
这是一个无需加载 \texttt{ctex} 即可直接编译的中文公式：$E = mc^2$。
\end{document}
```

### 2. Convert LaTeX Directly to Word (`.docx`)

Export a structured `.docx` with native editable Word equations alongside PDF compilation (or DOCX-only):

```bash
# Compile PDF + export structured DOCX (automatically runs multi-pass & bibtex/biber)
hjfy-pdflatex --hjfy-docx=paper.docx -interaction=nonstopmode main.tex

# Export DOCX only (writes main.docx and removes intermediate PDF)
hjfy-pdflatex --hjfy-docx-only -interaction=nonstopmode main.tex

# Force single-column Word layout (useful for easier reading/editing of 2-column IEEE/ACM papers)
hjfy-pdflatex --hjfy-docx=paper.docx --hjfy-docx-single-column main.tex
```

#### DOCX Export Flags

| CLI Flag | Environment Variable | Description |
|---|---|---|
| `--hjfy-docx <path>` | `HJFY_DOCX_OUT` | Enable structured `.docx` export to `<path>` |
| `--hjfy-docx-only` | — | Export `.docx` only (defaults to `<jobname>.docx` if `--hjfy-docx` is omitted) |
| `--hjfy-docx-single-column` | — | Flatten multi-column layouts into single-column Word flow |
| `--hjfy-docx-no-raster` | — | Disable PDF vector figure rasterization when embedding figures |
| `--hjfy-no-multipass` | — | Run a single pass instead of automatic multi-pass + `bibtex`/`biber` convergence |

### 3. Customize CJK Fonts, Language & Scale

All CJK font options work via CLI flags or environment variables:

| CLI Flag | Environment Variable | Description |
|---|---|---|
| `--cjk-lang <lang>` | `HJFY_CJK_LANG` | Preferred CJK variant: `zh-Hans` (default), `zh-Hant`, `ja`, `ko` |
| `--cjk-scale <f64>` | `HJFY_CJK_SCALE` | Visual scale relative to Latin font size (`0.5`–`1.5`, default `0.92`) |
| `--cjk-serif <path>` | `HJFY_CJK_SERIF` | Regular serif CJK font (`.otf`/`.ttf`/`.ttc`) |
| `--cjk-serif-bold <path>` | `HJFY_CJK_SERIF_BOLD` | Bold serif CJK font |
| `--cjk-sans <path>` | `HJFY_CJK_SANS` | Regular sans-serif CJK font |
| `--cjk-sans-bold <path>` | `HJFY_CJK_SANS_BOLD` | Bold sans-serif CJK font |
| `--cjk-mono <path>` | `HJFY_CJK_MONO` | Monospace CJK font |
| `--cjk-italic <path>` | `HJFY_CJK_ITALIC` | Italic/Kaiti CJK font (falls back to synthetic slant if unset) |

Example specifying custom Noto CJK fonts for Japanese:

```bash
hjfy-pdflatex \
  --cjk-lang ja \
  --cjk-serif /usr/share/fonts/opentype/noto/NotoSerifCJK-Regular.ttc \
  paper.tex
```

### 4. Engine-Accurate Plain-Text Extraction (Advanced)

Extract expanded prose paragraphs (with `<MATH>` placeholders and source file/line metadata) as JSONL without writing a PDF:

```bash
hjfy-pdflatex -draftmode -interaction=nonstopmode --hjfy-dump-prose=prose.jsonl main.tex
```

---

## Troubleshooting

- **`Fatal format file error; I'm stymied` or `pdflatex.fmt` not found**:
  - Make sure TeX Live is installed (including `pdflatex.ini` / `latex-base`) and `kpsewhich` is on your `PATH`.
  - `hjfy-pdflatex` automatically builds and caches a private compatible `pdflatex.fmt` when the host TeX Live is older than TeX Live 2026 (`pdfTeX 1.40.29`). You can customize the cache location with `HJFY_FMT_CACHE_DIR` or disable auto-caching with `HJFY_NO_AUTO_FMT=1`.
  - If you installed TeX Live 2026 alongside an older distro TeX Live, put TeX Live 2026's `bin` directory ahead of `/usr/bin` in your `PATH` to reuse it directly.
- **`CJK font initialization failed` / missing CJK glyphs**:
  - Install TeX Live's `fandol` fonts (`tlmgr install fandol`) or Noto CJK fonts (e.g., `sudo apt install fonts-noto-cjk` on Ubuntu/Debian), or pass `--cjk-serif /path/to/font.otf`.
- **Cross-compiling Linux `x86_64` from macOS**:
  - Developers on macOS can use `./scripts/build-linux-x86_64.sh` with Zig (`brew install zig`).

---

## Contributing

Contributions, bug reports, and pull requests are welcome! Please read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a PR.

---

## License & Acknowledgments

Licensed under **GPL-2.0-or-later** — see [LICENSE](LICENSE) for the full text.

`hjfy-pdflatex` builds directly upon the work of:
- **pdfTeX 1.40.29** and **TeX Live 2026** (Hàn Thế Thành, Karl Berry, and the TeX Live team)
- Open-source Rust libraries including `ttf-parser`, `subsetter`, `hayro`, and `zip`
