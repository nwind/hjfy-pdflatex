# AGENTS.md

Guidelines for coding agents working in `hjfy-latex` (`hjfy-pdflatex`).

## Project Overview

`hjfy-latex` builds `hjfy-pdflatex` — a drop-in, GPLv2+ `pdflatex` replacement based on **TeX Live 2026 `pdfTeX 1.40.29`** (C) extended with a **Rust CJK core** (`hjfy-cjk-core` + `hjfy-cjk-ffi`).

Core design invariants:
- **Zero `.tex` source intrusion**: Do NOT inject `ctex`, `xeCJK`, `fontspec`, or `unicode-math` into user papers.
- **100% binary compatibility with stock `pdflatex.fmt`**: CJK tokens use bit 30 (`HJFY_CJK_TOKEN_FLAG = 0x40000000`) inside 32-bit `halfword`s, leaving `cs_token_flag` (`4095`), `eqtb`, and all `0..255` tables untouched.
- **Selective CJK UTF-8 interception**: Only CJK ranges (Hanzi, Kana, Hangul, CJK punctuation, Fullwidth forms) are decoded into atomic `other_char` (catcode `12`) tokens. ASCII and non-CJK UTF-8 (`é`, `ü`, `—`, `±`, Cyrillic, `\DeclareUnicodeCharacter`) MUST remain untouched 8-bit byte streams for stock `utf8.def` / `T1` / `OT1` / `T2A`.
- **Keep C patches minimal**: Put all new font discovery, NFSS classification, kinsoku rules, OpenType/TrueType metrics, PDF CID subsetting, `/ToUnicode` CMap generation, and PDF bookmark UTF-16BE encoding in Rust (`crates/hjfy-cjk-core`), exposed through `crates/hjfy-cjk-ffi/include/hjfy_cjk.h`.

## Workspace Layout

- `crates/hjfy-cjk-core/` — Pure Rust CJK engine (`unicode.rs`, `kinsoku.rs`, `fonts.rs`, `pdf_embed.rs`, `prose_dump.rs`, `prose_trace.rs`).
- `crates/hjfy-docx/` — Structured LaTeX → Word (`.docx`) backend (OOXML, native OMML math, tables, footnotes, `hayro` PDF figure rasterization).
- `crates/hjfy-cjk-ffi/` — C ABI bridge (`include/hjfy_cjk.h`, `src/lib.rs`).
- `crates/hjfy-pdftex-sys/` — Patched `pdfTeX 1.40.29` C sources (`csrc/hjfy_pdftex_hooks.h`, `csrc/hjfy_pdftex_entry.c`, `csrc/pdftex0.c`, `csrc/pdftexini.c`, `csrc/pdftexd.h`, `csrc/pdftexcoerce.h`, `csrc/pdftex-pool.c`) and Cargo `cc` build script.
- `crates/hjfy-pdflatex/` — CLI entry point (`src/main.rs`), DOCX multi-pass orchestrator (`src/multipass.rs`), and real LaTeX→PDF/DOCX E2E tests (`tests/e2e_compile.rs`, `tests/e2e_docx.rs`).
- `scripts/sync-pdftex-src.sh` — Reproducible script to fetch TeX Live 2026 source and build baseline static libraries into `tmp/tl-build/`.

## C / TeX Pitfalls to Watch

- In `hjfy_pdftex_hooks.h`, always use global arrays `zmem[...]` and `zeqtb[...]` (not local register macros `mem`/`eqtb`).
- Any place in `pdftex0.c` that compares `curtok >= 4095` / `< 4095` or `curchr > 255` must guard `HJFY_IS_CJK_TOKEN(t)` / `curcmd != 12` so CJK tokens are never misclassified as control sequences.
- In `maincontrol` (`lab100` ligature lookahead), `curcmd == 12` must require `curchr < 0x100` so a CJK char immediately following a Latin letter (e.g. `Müller。`) terminates the Latin ligature loop cleanly.
- In `hjfy_append_cjk_math`, `noad` nucleus `math_type` for `sub_box` is `2` (not `3`, which is `sub_mlist`).
- For CFF OpenType fonts (e.g. Fandol OTF, Noto CJK OTF), `/FontFile3` with `/Subtype /CIDFontType0C` MUST contain the raw `CFF ` table bytes extracted from the subsetted SFNT, not the outer OpenType wrapper.

## Build & Verification

Before finishing any change:
1. Ensure TeX Live 2026 baseline libs exist in `tmp/tl-build/` (run `./scripts/sync-pdftex-src.sh` once if missing).
2. Run lints, unit tests, and E2E tests:
   ```bash
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   cargo build --release --bin hjfy-pdflatex
   ```
3. Never commit `tmp/`, `target/`, or generated `.pdf`/`.aux`/`.log` artifacts.
