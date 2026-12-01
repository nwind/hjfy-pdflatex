# Contributing to `hjfy-pdflatex`

Thank you for your interest in contributing to `hjfy-pdflatex`!

## Development Setup

### Prerequisites
- **TeX Live 2026** (with `pdflatex`, `kpsewhich`, and Fandol / Noto CJK fonts for E2E tests)
- **Rust toolchain** (edition 2024)
- **C/C++ compiler** (`clang` / `gcc`, or MSYS2 `MINGW64` on Windows)
- Optional verification utilities for PDF E2E checks: `qpdf`, `pdftotext`, `pdfinfo`

### Building Locally

```bash
# 1. Fetch TeX Live 2026 sources and compile baseline static libraries into tmp/tl-build/ (one-time)
./scripts/sync-pdftex-src.sh

# 2. Run linter, unit tests, and E2E tests
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# 3. Build release binary
cargo build --release --bin hjfy-pdflatex
```

## Architecture & Design Invariants

Please keep these core principles in mind when submitting changes:

1. **Zero `.tex` source intrusion**: Do not inject `ctex`, `xeCJK`, `fontspec`, or `unicode-math` into user papers.
2. **100% binary compatibility with stock `pdflatex.fmt`**: CJK tokens use bit 30 (`HJFY_CJK_TOKEN_FLAG = 0x40000000`) inside 32-bit `halfword`s, leaving `cs_token_flag`, `eqtb`, and all `0..255` tables intact.
3. **Selective CJK UTF-8 interception**: Only CJK ranges are decoded into atomic tokens; ASCII and non-CJK UTF-8 (`é`, `ü`, `—`, `±`, Cyrillic, `\DeclareUnicodeCharacter`) must continue flowing through stock `utf8.def` / `T1` / `OT1` / `T2A`.
4. **Keep C patches minimal**: Prefer placing new logic (font discovery, NFSS mapping, kinsoku rules, PDF embedding, DOCX/OMML conversion) in Rust (`crates/hjfy-cjk-core`, `crates/hjfy-docx`) rather than expanding C hooks in `crates/hjfy-pdftex-sys/csrc/`.

## Pull Request Checklist

- [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes cleanly.
- [ ] `cargo test --workspace` passes (including new unit or E2E tests covering your fix/feature).
- [ ] No generated files (`tmp/`, `target/`, `.pdf`, `.docx`, `.aux`, `.log`) are committed.
- [ ] Changes follow GPL-2.0-or-later compatibility.
