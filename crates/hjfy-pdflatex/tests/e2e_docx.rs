//! End-to-end LaTeX -> editable DOCX tests for `hjfy-pdflatex`.
//!
//! Compiles real bilingual academic LaTeX documents containing:
//! - Title, author, abstract, multi-level headings, CJK + Latin accents (`Müller`)
//! - Custom macros (`\newcommand`), `\iffalse` dead branches
//! - Inline & display math (`\frac`, `\sum`, `\sqrt`, Greek, CJK `\text{...}`, equation numbers)
//! - Native `\halign` tables (`booktabs` rules, `\multicolumn` `gridSpan`, `tabularx` measurement pass)
//! - Lists (`itemize`, `enumerate`), footnotes (`\footnote`), external links (`\href`)
//! - Embedded PDF vector figure rasterized in pure Rust via `hayro`
//! - `--hjfy-docx-only` mode (writes `.docx`, removes `.pdf`, preserves `.aux`)

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

fn bin_path() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_hjfy-pdflatex"))
}

fn read_zip_entries(docx_path: &Path) -> HashMap<String, Vec<u8>> {
    let file = File::open(docx_path).expect("open docx zip");
    let mut archive = zip::ZipArchive::new(file).expect("valid docx zip archive");
    let mut map = HashMap::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).expect("zip entry");
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf).expect("read zip entry");
        let name = entry.name().expect("utf8 zip entry name").into_owned();
        map.insert(name, buf);
    }
    map
}

#[test]
fn e2e_academic_bilingual_paper_to_editable_docx_with_omml_tables_and_hayro_pdf_figure() {
    let dir = std::env::temp_dir().join("hjfy_e2e_docx_full");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");

    // 1. First compile a tiny standalone PDF figure using hjfy-pdflatex itself so
    //    we test real PDF figure inclusion + pure-Rust `hayro` rasterization!
    let fig_tex = r#"\documentclass{article}
\pagestyle{empty}
\begin{document}
\fbox{\Large Vector Figure 1: $\alpha + \beta$}
\end{document}
"#;
    fs::write(dir.join("fig_vec.tex"), fig_tex).expect("write fig_vec.tex");
    let fig_out = Command::new(bin_path())
        .current_dir(&dir)
        .args([
            "-halt-on-error",
            "-interaction=nonstopmode",
            "fig_vec.tex",
        ])
        .output()
        .expect("compile fig_vec.tex");
    assert!(
        fig_out.status.success(),
        "fig_vec.tex failed:\n{}",
        String::from_utf8_lossy(&fig_out.stdout)
    );
    assert!(dir.join("fig_vec.pdf").is_file());

    // 2. Write a comprehensive bilingual academic paper.
    let paper_tex = r#"\documentclass{article}
\usepackage[T1]{fontenc}
\usepackage{amsmath}
\usepackage{amssymb}
\usepackage{booktabs}
\usepackage{graphicx}
\usepackage{hyperref}

\newcommand{\ours}{FlashDocx}

\title{基于原生 pdfTeX 的可编辑 DOCX 论文导出}
\author{张三 \and Müller}

\begin{document}
\maketitle

\begin{abstract}
本文提出 \ours{}，支持中英文混排、原生可编辑数学公式与学术三线表。\iffalse DEAD_BRANCH_SHOULD_NOT_APPEAR \fi
\end{abstract}

\section{引言与方法}
这里包含粗体\textbf{重要结论}、斜体\textit{emphasis}、等宽\texttt{code\_fn}、西文重音 Müller 与破折号 --- 以及一个脚注\footnote{这是脚注内容，含行内公式 $a^2 + b^2 = c^2$。}与超链接\href{https://example.org/paper}{项目主页}。

\subsection{核心公式}
行内公式：$\text{准确率} = \frac{\alpha + \beta}{n}$，以及黑板粗体 $x \in \mathbb{R}^d$ 与开方 $\sqrt{x_i}$。
\begin{equation}
\mathcal{L}(\theta) = \sum_{i=1}^{N} \frac{y_i^2}{\sigma_i}
\end{equation}

\subsection{实验列表与表格}
\begin{itemize}
  \item 第一条无序列表项
  \item 第二条无序列表项
\end{itemize}

\begin{enumerate}
  \item 第一条有序步骤
  \item 第二条有序步骤
\end{enumerate}

\begin{table}[h]
\centering
\caption{不同方法在基准上的对比}
\begin{tabular}{lcc}
\toprule
方法 & \multicolumn{2}{c}{指标表现} \\
\midrule
基线模型 & 88.2 & 91.0 \\
\ours{} & 95.6 & 97.4 \\
\bottomrule
\end{tabular}
\end{table}

\begin{figure}[h]
\centering
\includegraphics[width=0.6\textwidth]{fig_vec.pdf}
\caption{由 hayro 纯 Rust 渲染的矢量 PDF 插图}
\end{figure}

\end{document}
"#;
    fs::write(dir.join("paper.tex"), paper_tex).expect("write paper.tex");

    let docx_path = dir.join("paper.docx");
    // Pass 1 (build .aux) + Pass 2 (export .docx with converged refs/equations)
    for pass in 1..=2 {
        let mut cmd = Command::new(bin_path());
        cmd.current_dir(&dir).args([
            "-halt-on-error",
            "-file-line-error",
            "-interaction=nonstopmode",
        ]);
        if pass == 2 {
            cmd.arg(format!("--hjfy-docx={}", docx_path.display()));
        }
        cmd.arg("paper.tex");
        let out = cmd.output().expect("run hjfy-pdflatex");
        assert!(
            out.status.success(),
            "paper.tex pass {pass} failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    assert!(docx_path.is_file(), "expected paper.docx");
    assert!(dir.join("paper.pdf").is_file(), "default mode preserves paper.pdf");

    let entries = read_zip_entries(&docx_path);
    for required in [
        "[Content_Types].xml",
        "_rels/.rels",
        "word/document.xml",
        "word/_rels/document.xml.rels",
        "word/styles.xml",
        "word/numbering.xml",
        "word/settings.xml",
        "word/footnotes.xml",
    ] {
        assert!(entries.contains_key(required), "missing zip part {required}");
    }

    let doc_xml = String::from_utf8(entries["word/document.xml"].clone()).expect("utf8 doc xml");
    let fn_xml = String::from_utf8(entries["word/footnotes.xml"].clone()).expect("utf8 fn xml");
    let rels_xml =
        String::from_utf8(entries["word/_rels/document.xml.rels"].clone()).expect("utf8 rels xml");

    // 1. Macro expansion, dead branch filtering, CJK + Latin accents
    assert!(doc_xml.contains("FlashDocx"), "macro expanded:\n{doc_xml}");
    assert!(
        !doc_xml.contains("DEAD_BRANCH_SHOULD_NOT_APPEAR"),
        "dead branch must not appear"
    );
    assert!(doc_xml.contains("Müller"), "Latin accent preserved:\n{doc_xml}");
    assert!(doc_xml.contains("—"), "em-dash preserved:\n{doc_xml}");
    assert!(
        doc_xml.contains("<w:b/><w:bCs/></w:rPr><w:t xml:space=\"preserve\">重要结论</w:t>"),
        "CJK bold styling preserved:\n{doc_xml}"
    );

    // 2. Semantic styles: headings, lists, caption, hyperlink
    assert!(doc_xml.contains("w:val=\"Heading1\""), "Heading1 missing:\n{doc_xml}");
    assert!(doc_xml.contains("w:val=\"Heading2\""), "Heading2 missing:\n{doc_xml}");
    assert!(doc_xml.contains("<w:numPr>"), "list numPr missing:\n{doc_xml}");
    assert!(doc_xml.contains("不同方法在基准上的对比"), "table caption missing:\n{doc_xml}");
    assert!(
        doc_xml.contains("由 hayro 纯 Rust 渲染的矢量 PDF 插图"),
        "figure caption missing:\n{doc_xml}"
    );
    assert!(
        rels_xml.contains("https://example.org/paper"),
        "hyperlink missing:\n{rels_xml}"
    );

    // 3. Footnotes placed cleanly in footnotes.xml with reference in body
    assert!(doc_xml.contains("<w:footnoteReference"), "footnote ref missing:\n{doc_xml}");
    assert!(fn_xml.contains("这是脚注内容"), "footnote body missing:\n{fn_xml}");

    // 4. Native OMML editable math formulas (inline + display + CJK text + fraction + nary + radical)
    assert!(doc_xml.contains("<m:oMath>"), "inline OMML missing:\n{doc_xml}");
    assert!(doc_xml.contains("<m:oMathPara>"), "display OMML missing:\n{doc_xml}");
    assert!(doc_xml.contains("<m:f>"), "OMML fraction missing:\n{doc_xml}");
    assert!(doc_xml.contains("<m:rad>"), "OMML radical missing:\n{doc_xml}");
    assert!(doc_xml.contains("m:val=\"∑\""), "OMML sum nary missing:\n{doc_xml}");
    assert!(doc_xml.contains("准确率"), "CJK inside OMML missing:\n{doc_xml}");
    assert!(doc_xml.contains("double-struck"), "blackboard bold R missing:\n{doc_xml}");

    // 5. Native Word table with gridSpan for \multicolumn{2}{c}
    assert!(doc_xml.contains("<w:tbl>"), "table missing:\n{doc_xml}");
    assert!(doc_xml.contains("<w:gridSpan w:val=\"2\"/>"), "multicolumn gridSpan missing:\n{doc_xml}");
    assert!(doc_xml.contains("95.6"), "table cell value missing:\n{doc_xml}");

    // 6. PDF figure rasterized via pure-Rust `hayro` and embedded as PNG exactly once
    let png_media = entries
        .iter()
        .find(|(k, _)| k.starts_with("word/media/image") && k.ends_with(".png"));
    assert!(
        png_media.is_some(),
        "expected hayro-rasterized PNG in word/media/, entries: {:?}",
        entries.keys().collect::<Vec<_>>()
    );
    let (_, png_bytes) = png_media.unwrap();
    assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "valid PNG header");
    assert_eq!(
        doc_xml.matches("<w:drawing>").count(),
        1,
        "figure image must be embedded exactly once:\n{doc_xml}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn e2e_docx_only_mode_removes_pdf_and_derives_default_docx_name() {
    let dir = std::env::temp_dir().join("hjfy_e2e_docx_only");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");

    let tex = r#"\documentclass{article}
\begin{document}
\section{Only Docx}
测试仅输出 DOCX 模式：$E = mc^2$。
\end{document}
"#;
    fs::write(dir.join("only.tex"), tex).expect("write only.tex");

    let out = Command::new(bin_path())
        .current_dir(&dir)
        .args([
            "-halt-on-error",
            "-interaction=nonstopmode",
            "--hjfy-docx-only",
            "only.tex",
        ])
        .output()
        .expect("run hjfy-pdflatex --hjfy-docx-only");
    assert!(
        out.status.success(),
        "only.tex failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    let docx_path = dir.join("only.docx");
    assert!(docx_path.is_file(), "expected derived only.docx");
    assert!(dir.join("only.aux").is_file(), "expected only.aux preserved");
    assert!(
        !dir.join("only.pdf").exists(),
        "--hjfy-docx-only must not leave only.pdf on disk"
    );

    let entries = read_zip_entries(&docx_path);
    let doc_xml = String::from_utf8(entries["word/document.xml"].clone()).expect("utf8 doc xml");
    assert!(doc_xml.contains("测试仅输出 DOCX 模式"), "{doc_xml}");
    assert!(doc_xml.contains("<m:oMath>"), "{doc_xml}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn e2e_single_command_auto_multipass_and_auto_bibtex() {
    let dir = std::env::temp_dir().join("hjfy_e2e_docx_auto_bibtex");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");

    let bib = r#"@article{vaswani2017attention,
  title={Attention Is All You Need},
  author={Vaswani, Ashish and Shazeer, Noam},
  journal={NeurIPS},
  year={2017}
}
"#;
    let tex = r#"\documentclass{article}
\usepackage{hyperref}
\begin{document}
\section{Introduction}\label{sec:intro}
As discussed in Section~\ref{sec:method}, Transformer~\cite{vaswani2017attention} changed NLP.

\section{Method}\label{sec:method}
Back to Section~\ref{sec:intro}.

\bibliographystyle{plain}
\bibliography{refs}
\end{document}
"#;
    fs::write(dir.join("refs.bib"), bib).expect("write refs.bib");
    fs::write(dir.join("auto.tex"), tex).expect("write auto.tex");

    // Single invocation from a completely clean directory (no .aux, no .bbl)!
    let out = Command::new(bin_path())
        .current_dir(&dir)
        .args([
            "-halt-on-error",
            "-interaction=nonstopmode",
            "--hjfy-docx-only",
            "auto.tex",
        ])
        .output()
        .expect("run single-command hjfy-pdflatex --hjfy-docx-only");
    assert!(
        out.status.success(),
        "auto.tex failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    let docx_path = dir.join("auto.docx");
    assert!(docx_path.is_file(), "expected auto.docx");
    assert!(dir.join("auto.bbl").is_file(), "expected auto-generated auto.bbl");
    assert!(!dir.join("auto.pdf").exists(), "expected auto.pdf removed in docx-only mode");

    let entries = read_zip_entries(&docx_path);
    let doc_xml = String::from_utf8(entries["word/document.xml"].clone()).expect("utf8 doc xml");
    assert!(!doc_xml.contains("??"), "unresolved ref remaining:\n{doc_xml}");
    assert!(!doc_xml.contains("[?]"), "unresolved cite remaining:\n{doc_xml}");
    assert!(
        doc_xml.contains("Attention is all you need"),
        "bibliography missing:\n{doc_xml}"
    );
    assert!(
        doc_xml.contains("w:anchor=\"cite_vaswani2017attention\"")
            && doc_xml.contains("w:name=\"cite_vaswani2017attention\""),
        "citation internal hyperlink + bookmark missing:\n{doc_xml}"
    );
    assert!(doc_xml.contains("w:anchor=\"section_2\""), "Section 2 ref missing:\n{doc_xml}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn e2e_author_empty_base_scripts_degrade_to_vert_align_and_complex_omml_gets_zws() {
    let dir = std::env::temp_dir().join("hjfy_e2e_docx_author_scripts");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");

    let tex = r#"\documentclass{article}
\usepackage{amsmath}
\title{Visual Navigation}
\author{Yifei Dong$^{1,*}$, Fengyi Wu$^{1,*}$, Yilong Dai$^{1}$, Alice\textsuperscript{2,$\dagger$}\\
$^1$University of Washington, $^2$Microsoft Research\\
$^*$Equal contribution, $^\dagger$Corresponding author}
\date{}
\begin{document}
\maketitle
Water is H$_2$O, carbon isotope is ${}^{14}\mathrm{C}$, and fractional superscript is $^{\frac{1}{2}}$.
\end{document}
"#;
    fs::write(dir.join("authors.tex"), tex).expect("write authors.tex");

    let out = Command::new(bin_path())
        .current_dir(&dir)
        .args([
            "-halt-on-error",
            "-interaction=nonstopmode",
            "--hjfy-docx-only",
            "authors.tex",
        ])
        .output()
        .expect("run hjfy-pdflatex --hjfy-docx-only");
    assert!(
        out.status.success(),
        "authors.tex failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    let docx_path = dir.join("authors.docx");
    assert!(docx_path.is_file(), "expected authors.docx");
    let entries = read_zip_entries(&docx_path);
    let doc_xml = String::from_utf8(entries["word/document.xml"].clone()).expect("utf8 doc xml");

    // 1. Plain empty-base author/affiliation/note superscripts & chemical subscripts
    //    degrade to native Word <w:vertAlign> text runs (no <m:sSup><m:e/></m:sSup>).
    assert!(
        doc_xml.contains("<w:vertAlign w:val=\"superscript\"/></w:rPr><w:t xml:space=\"preserve\">1,*</w:t>"),
        "expected native superscript 1,*:\n{doc_xml}"
    );
    assert!(
        doc_xml.contains("<w:vertAlign w:val=\"superscript\"/></w:rPr><w:t xml:space=\"preserve\">1</w:t>"),
        "expected native superscript 1:\n{doc_xml}"
    );
    assert!(
        doc_xml.contains("<w:vertAlign w:val=\"superscript\"/></w:rPr><w:t xml:space=\"preserve\">*</w:t>"),
        "expected native superscript *:\n{doc_xml}"
    );
    assert!(
        doc_xml.contains("<w:vertAlign w:val=\"superscript\"/></w:rPr><w:t xml:space=\"preserve\">†</w:t>"),
        "expected native superscript †:\n{doc_xml}"
    );
    assert!(
        doc_xml.contains("<w:vertAlign w:val=\"subscript\"/></w:rPr><w:t xml:space=\"preserve\">2</w:t>"),
        "expected native subscript 2 for H2O:\n{doc_xml}"
    );

    // 2. Complex empty-base scripts (${}^{14}\mathrm{C} and $^{\frac{1}{2}}$) remain OMML
    //    and populate <m:e> with a zero-width space so Word/WPS never draws a dotted box.
    assert!(
        !doc_xml.contains("<m:sSup><m:e></m:e>")
            && !doc_xml.contains("<m:sSup><m:e/>")
            && !doc_xml.contains("<m:sSub><m:e></m:e>")
            && !doc_xml.contains("<m:sSub><m:e/>")
            && !doc_xml.contains("<m:sSubSup><m:e></m:e>")
            && !doc_xml.contains("<m:sSubSup><m:e/>"),
        "found empty OMML script base that causes Word dotted placeholder box:\n{doc_xml}"
    );
    assert_eq!(
        doc_xml
            .matches("<m:sSup><m:e><m:r><m:t>&#x200B;</m:t></m:r></m:e><m:sup>")
            .count(),
        2,
        "expected ZWS-protected OMML <m:sSup> for isotope and fractional superscript:\n{doc_xml}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn e2e_box_shifted_scripts_and_raggedright_front_matter_alignment() {
    let dir = std::env::temp_dir().join("hjfy_e2e_docx_box_scripts_align");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");

    // Simulate LaTeX2e 2026+ non-math \textsuperscript / \textsubscript (\raise/\lower\hbox)
    // and Copernicus-style \raggedright / \flushleft front-matter layout.
    let tex = r#"\documentclass{article}
\makeatletter
\def\maketitle{%
  \begingroup
    \raggedright
    {\LARGE\bfseries\@title\par}%
    {\large\flushleft\@author\par}%
  \endgroup}
\makeatother
\title{Left Aligned Manuscript Title}
\author{last first\leavevmode\raise 4.35pt\hbox{\fontsize{8}{8}\selectfont 1}, Alice\leavevmode\raise 4.35pt\hbox{\fontsize{8}{8}\selectfont 2,$\dagger$}\\
{\normalsize\leavevmode\raise 3.63pt\hbox{\fontsize{7}{7}\selectfont 1}some institute, china}}
\begin{document}
\maketitle

Water is H\lower 1.5pt\hbox{\fontsize{7}{7}\selectfont 2}O and typeset by \TeX.

\begin{center}
Centered body note.
\end{center}

\begin{flushright}
Right aligned sign-off.
\end{flushright}
\end{document}
"#;
    fs::write(dir.join("boxed.tex"), tex).expect("write boxed.tex");

    let out = Command::new(bin_path())
        .current_dir(&dir)
        .args([
            "-halt-on-error",
            "-interaction=nonstopmode",
            "--hjfy-docx-only",
            "boxed.tex",
        ])
        .output()
        .expect("run hjfy-pdflatex --hjfy-docx-only");
    assert!(
        out.status.success(),
        "boxed.tex failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    let docx_path = dir.join("boxed.docx");
    assert!(docx_path.is_file(), "expected boxed.docx");
    let entries = read_zip_entries(&docx_path);
    let doc_xml = String::from_utf8(entries["word/document.xml"].clone()).expect("utf8 doc xml");

    // 1. Box-shifted author & affiliation markers emit native Word superscript without double-shrunk 8pt/7pt sizes
    assert!(
        doc_xml.contains("<w:vertAlign w:val=\"superscript\"/></w:rPr><w:t xml:space=\"preserve\">1</w:t>"),
        "expected native superscript 1 for author/affil marker:\n{doc_xml}"
    );
    assert!(
        doc_xml.contains("<w:vertAlign w:val=\"superscript\"/></w:rPr><w:t xml:space=\"preserve\">2,</w:t>"),
        "expected native superscript 2, in mixed raised box:\n{doc_xml}"
    );
    assert!(
        doc_xml.contains("<w:vertAlign w:val=\"superscript\"/></w:rPr><w:t xml:space=\"preserve\">†</w:t>"),
        "expected native superscript † for inline math inside raised box:\n{doc_xml}"
    );
    assert!(
        !doc_xml.contains("<w:sz w:val=\"16\"/>") && !doc_xml.contains("<w:sz w:val=\"14\"/>"),
        "superscript/subscript runs must not emit double-shrunk 8pt/7pt sizes:\n{doc_xml}"
    );

    // 2. Box-shifted subscript works while full-size \TeX stays on the baseline
    assert!(
        doc_xml.contains("<w:vertAlign w:val=\"subscript\"/></w:rPr><w:t xml:space=\"preserve\">2</w:t>"),
        "expected native subscript 2 for H2O:\n{doc_xml}"
    );
    assert!(
        doc_xml.contains("typeset by TEX."),
        "expected \\TeX to remain baseline text without subscripting E:\n{doc_xml}"
    );

    // 3. Explicit \raggedright / \flushleft front matter overrides Title/Author centered style,
    //    and \begin{center} / \begin{flushright} preserve body alignment.
    assert!(
        doc_xml.contains("<w:pStyle w:val=\"Title\"/><w:jc w:val=\"left\"/>"),
        "expected left alignment on raggedright Title:\n{doc_xml}"
    );
    assert!(
        doc_xml.contains("<w:pStyle w:val=\"Author\"/><w:jc w:val=\"left\"/>"),
        "expected left alignment on flushleft Author/Affiliation:\n{doc_xml}"
    );
    assert!(
        doc_xml.contains("<w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:t xml:space=\"preserve\">Centered body note.</w:t></w:r>"),
        "expected center alignment on center env:\n{doc_xml}"
    );
    assert!(
        doc_xml.contains("<w:pPr><w:jc w:val=\"right\"/></w:pPr><w:r><w:t xml:space=\"preserve\">Right aligned sign-off.</w:t></w:r>"),
        "expected right alignment on flushright env:\n{doc_xml}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn e2e_fleqn_equation_cases_and_align_numbering_matches_pdf_only() {
    let dir = std::env::temp_dir().join("hjfy_e2e_docx_fleqn_align_issue2");
    let _ = fs::remove_dir_all(&dir);
    let pdf_only_dir = dir.join("pdf_only");
    let with_docx_dir = dir.join("with_docx");
    fs::create_dir_all(&pdf_only_dir).expect("create pdf_only dir");
    fs::create_dir_all(&with_docx_dir).expect("create with_docx dir");

    // Regression test for GitHub issue #2:
    // 1. In `fleqn` + `amsmath`, `\measure@` runs `\unvbox\z@ \unpenalty \global\setbox\@ne\lastbox`
    //    on an `\halign` box. Zero-width DOCX anchor whatsits (`TABLE_END`) must remain invisible
    //    to `\lastbox`, `\unpenalty`, `\unskip`, and `\last*` primitives so `align` numbering and
    //    PDF layout match PDF-only mode exactly.
    // 2. Inside an `fleqn` `\begin{equation}` containing `\begin{cases}...\end{cases}`, the outer
    //    `ANCHOR_MATH` and `(1)` tag must be preserved in DOCX rather than collapsing to the inner
    //    `cases` table alone.
    let tex = r#"\documentclass[fleqn]{article}
\usepackage{amsmath}
\begin{document}
\section{Introduction}
Intro text before equations.
\begin{equation}
F_{\mathrm{D}}(z)=
\begin{cases}
1, & D(z),\\
0, & \text{otherwise},
\end{cases}
\label{eq:c}
\end{equation}
where
\begin{align}
D(z) &= \left[\delta(z)>1.2\right] \wedge \left[\beta(z)>P_{5}\{\beta(t)\}\right],\\
C(z) &= \left[z_{\mathrm{c}}(t)\ \text{is finite and in range}\right] \wedge \left[z>z_{\mathrm{c}}(t)\right].
\end{align}
\end{document}
"#;
    fs::write(pdf_only_dir.join("paper.tex"), tex).expect("write pdf_only paper.tex");
    fs::write(with_docx_dir.join("paper.tex"), tex).expect("write with_docx paper.tex");

    // Compile PDF-only (two passes so cross-references converge identically to multipass DOCX).
    for pass in 1..=2 {
        let out = Command::new(bin_path())
            .current_dir(&pdf_only_dir)
            .args(["-halt-on-error", "-interaction=nonstopmode", "paper.tex"])
            .output()
            .expect("run PDF-only pass");
        assert!(
            out.status.success(),
            "PDF-only pass {pass} failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // Compile PDF + DOCX simultaneously with `-halt-on-error`.
    let docx_out = Command::new(bin_path())
        .current_dir(&with_docx_dir)
        .args([
            "--hjfy-docx=paper.docx",
            "-halt-on-error",
            "-interaction=nonstopmode",
            "paper.tex",
        ])
        .output()
        .expect("run DOCX+PDF compile");
    assert!(
        docx_out.status.success(),
        "DOCX+PDF compile failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&docx_out.stdout),
        String::from_utf8_lossy(&docx_out.stderr)
    );

    let pdf_only_path = pdf_only_dir.join("paper.pdf");
    let with_docx_pdf_path = with_docx_dir.join("paper.pdf");
    let docx_path = with_docx_dir.join("paper.docx");
    assert!(pdf_only_path.is_file(), "expected pdf_only/paper.pdf");
    assert!(with_docx_pdf_path.is_file(), "expected with_docx/paper.pdf");
    assert!(docx_path.is_file(), "expected with_docx/paper.docx");

    // If `pdftotext` is installed, verify exact text parity between PDF-only and DOCX+PDF outputs.
    if let (Ok(t1), Ok(t2)) = (
        Command::new("pdftotext").args([pdf_only_path.as_os_str(), "-".as_ref()]).output(),
        Command::new("pdftotext").args([with_docx_pdf_path.as_os_str(), "-".as_ref()]).output(),
    ) && t1.status.success()
        && t2.status.success()
    {
        let txt1 = String::from_utf8_lossy(&t1.stdout);
        let txt2 = String::from_utf8_lossy(&t2.stdout);
        assert_eq!(txt1, txt2, "PDF text must match PDF-only mode exactly");
        assert!(txt2.contains("(1)"), "expected (1) in PDF:\n{txt2}");
        assert!(txt2.contains("(2)"), "expected (2) in PDF:\n{txt2}");
        assert!(txt2.contains("(3)"), "expected (3) in PDF:\n{txt2}");
    }

    // Verify DOCX contains all three equation numbers and the full `F_D(z) = { cases }` formula.
    let entries = read_zip_entries(&docx_path);
    let doc_xml = String::from_utf8(entries["word/document.xml"].clone()).expect("utf8 doc xml");
    assert!(
        doc_xml.contains("<w:t xml:space=\"preserve\">(1)</w:t>"),
        "expected equation number (1) in DOCX:\n{doc_xml}"
    );
    assert!(
        doc_xml.contains("<w:t xml:space=\"preserve\">(2)</w:t>"),
        "expected equation number (2) in DOCX:\n{doc_xml}"
    );
    assert!(
        doc_xml.contains("<w:t xml:space=\"preserve\">(3)</w:t>"),
        "expected equation number (3) in DOCX:\n{doc_xml}"
    );
    assert!(
        doc_xml.contains("<m:t xml:space=\"preserve\">F</m:t>")
            && doc_xml.contains("<m:begChr m:val=\"{\"/>")
            && doc_xml.contains("<m:t xml:space=\"preserve\">otherwise</m:t>"),
        "expected full fleqn equation with F_D(z) and braced cases in DOCX:\n{doc_xml}"
    );

    let _ = fs::remove_dir_all(&dir);
}
