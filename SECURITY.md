# Security Policy

## Reporting a Vulnerability

Because `hjfy-pdflatex` processes untrusted `.tex`, font, and PDF inputs through both C (`pdfTeX`) and Rust (`hjfy-cjk-core`, `hjfy-docx`) components, we take memory safety and security issues seriously.

If you discover a security vulnerability (such as a crash, memory corruption, arbitrary file access beyond standard TeX `openin`/`openout` rules, or command execution):

1. **Please do NOT open a public GitHub issue.**
2. Report it privately using [GitHub Security Advisories](https://github.com/nwind/hjfy-pdflatex/security/advisories/new).
3. Include a minimal `.tex` or input reproducer, your OS / TeX Live version, and `hjfy-pdflatex --version` output.

We will acknowledge your report as soon as possible and coordinate a fix before public disclosure.
