---
name: Bug Report
about: Report a compilation failure, CJK typesetting bug, or DOCX export issue
title: "[Bug] "
labels: bug
---

## Environment
- **OS & Architecture**: (e.g., macOS 15 arm64, Ubuntu 24.04 x86_64, Windows 11 x86_64)
- **TeX Live Version**: (output of `pdflatex --version | head -n 2`)
- **`hjfy-pdflatex` Version**: (output of `hjfy-pdflatex --version | head -n 2`)
- **Mode**: [ ] PDF compilation  [ ] DOCX export (`--hjfy-docx`)  [ ] Prose dump (`--hjfy-dump-prose`)

## Command Run
```bash
hjfy-pdflatex ...
```

## Minimal Reproducible `.tex` Example
```latex
\documentclass{article}
\begin{document}
...
\end{document}
```

## Expected Behavior
Describe what you expected to happen.

## Actual Behavior / Logs
Paste the relevant console output, `.log` excerpt, or screenshot of the PDF/DOCX rendering issue.
