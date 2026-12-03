//! End-to-end compilation tests for `hjfy-pdflatex`.
//!
//! Invokes the compiled `hjfy-pdflatex` binary on real LaTeX documents using the
//! host TeX Live installation, then verifies PDF validity (`qpdf --check`),
//! extracted text (`pdftotext`), and UTF-16BE PDF bookmarks (`qpdf --json`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn bin_path() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_hjfy-pdflatex"))
}

fn compile_twice(dir: &Path, tex_name: &str, tex_content: &str) -> PathBuf {
    fs::create_dir_all(dir).expect("create temp test dir");
    fs::write(dir.join(tex_name), tex_content).expect("write tex file");

    for pass in 1..=2 {
        let out = Command::new(bin_path())
            .current_dir(dir)
            .args([
                "-halt-on-error",
                "-file-line-error",
                "-interaction=nonstopmode",
                tex_name,
            ])
            .output()
            .expect("spawn hjfy-pdflatex");
        assert!(
            out.status.success(),
            "hjfy-pdflatex pass {pass} failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );
    }

    let pdf_path = dir.join(tex_name.replace(".tex", ".pdf"));
    assert!(pdf_path.is_file(), "expected PDF at {}", pdf_path.display());

    // Validate PDF structure with qpdf if installed.
    if let Ok(qpdf) = Command::new("qpdf")
        .args(["--check"])
        .arg(&pdf_path)
        .output()
    {
        assert!(
            qpdf.status.success(),
            "qpdf --check failed:\n{}",
            String::from_utf8_lossy(&qpdf.stderr)
        );
    }

    pdf_path
}

fn extract_text(pdf: &Path) -> String {
    let out = Command::new("pdftotext")
        .arg(pdf)
        .arg("-")
        .output()
        .expect("run pdftotext");
    assert!(
        out.status.success(),
        "pdftotext failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !stderr.contains("Syntax Warning"),
        "unexpected Poppler warning:\n{stderr}"
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn e2e_english_baseline_with_microtype_and_accents() {
    let dir = std::env::temp_dir().join("hjfy_e2e_en_baseline");
    let _ = fs::remove_dir_all(&dir);
    let pdf = compile_twice(
        &dir,
        "en.tex",
        r#"\documentclass{article}
\usepackage[T1]{fontenc}
\usepackage{microtype}
\usepackage{hyperref}
\begin{document}
\section{Introduction}
Hello M\"uller and Müller --- $E=mc^2$, $\pm 1$, $2 \times 3$.
\end{document}
"#,
    );
    let text = extract_text(&pdf);
    assert!(text.contains("Introduction"), "text:\n{text}");
    assert!(text.contains("Müller"), "text:\n{text}");
    assert!(text.contains("—"), "text:\n{text}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn e2e_multilingual_cjk_styles_math_and_bookmarks() {
    let dir = std::env::temp_dir().join("hjfy_e2e_cjk_full");
    let _ = fs::remove_dir_all(&dir);
    let pdf = compile_twice(
        &dir,
        "cjk.tex",
        r#"\documentclass{article}
\usepackage[T1]{fontenc}
\usepackage{amsmath}
\usepackage{microtype}
\usepackage{hyperref}
\title{基于原生 pdfTeX 的多语种学术排版}
\author{张三 \and Müller}
\begin{document}
\maketitle
\section{引言与背景}
\MakeUppercase{引言与背景} --- 简体中文、繁體中文、日本語テスト、한국어 테스트，混合 English 与 Müller。
\textbf{粗体中文}、\textit{斜体中文}、\textsf{黑体中文}、\texttt{等宽中文}。
\section{数学公式}
行内公式：$\text{准确率} = \frac{\text{正确数}}{\text{总数}}$，以及裸数学中文：$x_{\text{总}} + 中文$。
\end{document}
"#,
    );

    let text = extract_text(&pdf);
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    for expected in [
        "基于原生",
        "引言与背景",
        "简体中文",
        "繁體中文",
        "日本語テスト",
        "한국어테스트",
        "Müller。",
        "粗体中文",
        "斜体中文",
        "黑体中文",
        "等宽中文",
        "准确率",
        "正确数",
        "总数",
        "x总+中文",
    ] {
        assert!(
            compact.contains(expected),
            "missing `{expected}` in:\n{text}"
        );
    }

    // Verify UTF-16BE Chinese PDF bookmarks via qpdf JSON output.
    if let Ok(out) = Command::new("qpdf")
        .args(["--json", "--json-key=outlines"])
        .arg(&pdf)
        .output()
        && out.status.success()
    {
        let json = String::from_utf8_lossy(&out.stdout);
        assert!(
            json.contains("引言与背景") && json.contains("数学公式"),
            "missing Chinese outlines in qpdf json:\n{json}"
        );
    }

    // Verify compact font subsetting (must be well under 1 MiB, not 18 MiB).
    let meta = fs::metadata(&pdf).expect("pdf metadata");
    assert!(
        meta.len() < 1_000_000,
        "PDF unexpectedly large ({} bytes); font subsetting may have failed",
        meta.len()
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn e2e_pdftex_native_packages_listings_px_pdfinfo_drivers() {
    let dir = std::env::temp_dir().join("hjfy_e2e_pdftex_compat");
    let _ = fs::remove_dir_all(&dir);
    let pdf = compile_twice(
        &dir,
        "compat.tex",
        r#"\pdfminorversion=7
\pdfinfo{/CustomTag (hjfy-pdflatex-native)}
\documentclass[pdftex]{article}
\usepackage[T1]{fontenc}
\usepackage[pdftex]{graphicx}
\usepackage[pdftex]{xcolor}
\usepackage{listings}
\usepackage{microtype}
\usepackage[pdftex]{hyperref}
\hypersetup{pdftitle={原生 pdfTeX 兼容测试},pdfauthor={测试作者}}
\begin{document}
\section{原语与宏包兼容}
像素单位：\hspace{12px}这是 12px 后的中文，\textcolor{blue}{蓝色中文文本}。
\newsavebox{\hjfyxformbox}
\savebox{\hjfyxformbox}{FormXObject-Box}
\pdfxform\hjfyxformbox
表单对象旁边的中文：\pdfrefxform\pdflastxform{} 依然完整。
\begin{lstlisting}[language=Python]
# 中文注释
def greet():
    return "你好世界"
\end{lstlisting}
\end{document}
"#,
    );

    let text = extract_text(&pdf);
    assert!(text.contains("原语与宏包兼容"), "text:\n{text}");
    assert!(text.contains("蓝色中文文本"), "text:\n{text}");
    assert!(text.contains("表单对象旁边的中文"), "text:\n{text}");
    assert!(text.contains("依然完整"), "text:\n{text}");
    assert!(text.contains("中文注释"), "text:\n{text}");
    assert!(text.contains("你好世界"), "text:\n{text}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn e2e_prose_trace_captures_active_lines_macros_and_skips_dead_branches() {
    let dir = std::env::temp_dir().join("hjfy_e2e_prose_trace");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let tex_path = dir.join("trace_main.tex");
    let inc_path = dir.join("sub.tex");
    let sty_path = dir.join("localhelper.sty");
    let trace_path = dir.join("prose_trace.json");

    fs::write(
        &sty_path,
        "\\ProvidesPackage{localhelper}\n\\newcommand{\\mybadge}[1]{\\textbf{[Note]} #1}\n\\newcommand{\\mykey}[1]{\\expandafter\\def\\csname hjfykey@#1\\endcsname{1}}\n",
    )
    .unwrap();
    fs::write(
        &inc_path,
        "Included visible prose line.\n\\iffalse\nDead included line.\n\\fi\n",
    )
    .unwrap();
    fs::write(
        &tex_path,
        r#"\documentclass{article}
\usepackage{amsmath}
\usepackage{localhelper}
\newcommand{\mycard}[2]{\textbf{#2}}
\begin{document}
Direct prose on line six.
\iffalse
Dead branch text on line eight should not appear.
\begin{table}
Dead table caption text.
\end{table}
\fi
\mycard{unused-key}{Macro expanded visible text}
\mybadge{Custom badge prose content}
\mykey{secret_token}
\input{sub.tex}
\end{document}
"#,
    )
    .unwrap();

    let out = Command::new(bin_path())
        .current_dir(&dir)
        .arg(format!("--hjfy-trace-prose={}", trace_path.display()))
        .arg("-interaction=nonstopmode")
        .arg("trace_main.tex")
        .output()
        .expect("failed to invoke hjfy-pdflatex");
    assert!(
        out.status.success(),
        "hjfy-pdflatex failed:\n{}",
        String::from_utf8_lossy(&out.stdout)
    );

    let json = fs::read_to_string(&trace_path).expect("trace json should be written");
    assert!(json.contains("\"schema_version\":2"), "json:\n{json}");
    assert!(json.contains("\"trace_main.tex\""), "json:\n{json}");
    assert!(json.contains("\"sub.tex\""), "json:\n{json}");
    // Packages: localhelper (local) and amsmath/article (dist)
    assert!(
        json.contains("\"localhelper\":{\"ext\":\"sty\",\"origin\":\"local\",\"path\":\"localhelper.sty\"}"),
        "missing localhelper package:\n{json}"
    );
    assert!(
        json.contains("\"amsmath\":{\"ext\":\"sty\",\"origin\":\"dist\"}"),
        "missing dist amsmath package:\n{json}"
    );
    // Line 6: direct prose with column spans & env
    assert!(json.contains("\"6\":{\"d\":"), "missing line 6:\n{json}");
    assert!(json.contains("\"spans\":[["), "missing spans:\n{json}");
    assert!(json.contains("\"envs_seen\":["), "missing envs_seen:\n{json}");
    // Dead \iffalse branch (lines 8-11) and dead table env must NOT appear
    assert!(!json.contains("\"8\":{"), "dead branch line 8 leaked:\n{json}");
    assert!(!json.contains("\"table\""), "dead table env leaked:\n{json}");
    // Line 13: \mycard macro expansion must appear with m > 0
    assert!(json.contains("\"13\":{"), "missing macro line 13:\n{json}");
    assert!(json.contains("Macroexpanded") || json.contains("Macro"), "json:\n{json}");
    // Macro evidence: mybadge has prose_chars > 0; mykey has csname_hits > 0 and prose_chars == 0
    assert!(
        json.contains("\"mybadge\":{\"prose_chars\":") && !json.contains("\"mybadge\":{\"prose_chars\":0"),
        "expected mybadge prose evidence:\n{json}"
    );
    assert!(
        json.contains("\"mykey\":{\"prose_chars\":0,\"math_chars\":0,\"tt_chars\":0,\"csname_hits\":1"),
        "expected mykey csname sink evidence:\n{json}"
    );
    // sub.tex line 1 visible, line 3 dead
    assert!(json.contains("Included"), "missing sub.tex line 1:\n{json}");
    assert!(!json.contains("Deadincluded"), "dead sub.tex line leaked:\n{json}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn e2e_prose_trace_normalizes_robust_and_xparse_macros() {
    let dir = std::env::temp_dir().join("hjfy_e2e_prose_trace_robust");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let tex_path = dir.join("robust_main.tex");
    let trace_path = dir.join("prose_trace.json");

    fs::write(
        &tex_path,
        r#"\documentclass{article}
\usepackage{xcolor}
\newcommand{\showdelete}{1}
\DeclareRobustCommand{\myadd}[1]{%
  \if\showdelete0%
    {\begingroup\color{blue}#1\endgroup}%
  \else%
    {#1}%
  \fi%
}
\DeclareRobustCommand{\mydel}[1]{%
  \if\showdelete0%
    {\begingroup\color{red}#1\endgroup}%
  \fi%
}
\NewDocumentCommand{\myrev}{m}{\begingroup\color{blue}#1\endgroup}
\begin{document}
\myadd{Robust macro emitted visible prose.}
\mydel{Hidden deleted prose should emit nothing.}
\myrev{Modern xparse macro emitted visible prose.}
\end{document}
"#,
    )
    .unwrap();

    let out = Command::new(bin_path())
        .current_dir(&dir)
        .arg(format!("--hjfy-trace-prose={}", trace_path.display()))
        .arg("-interaction=nonstopmode")
        .arg("robust_main.tex")
        .output()
        .expect("failed to invoke hjfy-pdflatex");
    assert!(
        out.status.success(),
        "hjfy-pdflatex failed:\n{}",
        String::from_utf8_lossy(&out.stdout)
    );

    let json = fs::read_to_string(&trace_path).expect("trace json should be written");
    assert!(
        json.contains("\"myadd\":{\"prose_chars\":") && !json.contains("\"myadd\":{\"prose_chars\":0"),
        "expected DeclareRobustCommand \\myadd prose evidence:\n{json}"
    );
    assert!(
        json.contains("\"myrev\":{\"prose_chars\":") && !json.contains("\"myrev\":{\"prose_chars\":0"),
        "expected NewDocumentCommand \\myrev prose evidence:\n{json}"
    );
    assert!(
        !json.contains("Hiddendeleted"),
        "hidden \\mydel branch should not emit prose:\n{json}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn e2e_prose_dump_emits_spaced_text_math_markers_macros_and_filters_code() {
    let dir = std::env::temp_dir().join("hjfy_e2e_prose_dump");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let tex_path = dir.join("dump_main.tex");
    let inc_path = dir.join("sec_intro.tex");
    let dump_path = dir.join("prose_dump.jsonl");

    fs::write(
        &inc_path,
        "We evaluate \\ours{} on efficient workflow benchmarks with $N = 1024$ tokens.\n",
    )
    .unwrap();
    fs::write(
        &tex_path,
        r#"\documentclass{article}
\newcommand{\ours}{FlashAttention}
\begin{document}
\begin{abstract}
We propose \ours{} for Low-Rank Adaptation (LoRA) in Schr\"odinger systems.
\end{abstract}
\section{Introduction}
Use \texttt{internal\_debug\_fn} only when debugging; see \input{sec_intro.tex}
\iffalse
Dead branch SecretPhrase should never be dumped.
\fi
\begin{verbatim}
VerbatimSecretToken = 42
\end{verbatim}
\end{document}
"#,
    )
    .unwrap();

    let out = Command::new(bin_path())
        .current_dir(&dir)
        .arg("-draftmode")
        .arg("-interaction=nonstopmode")
        .arg(format!("--hjfy-dump-prose={}", dump_path.display()))
        .arg("dump_main.tex")
        .output()
        .expect("failed to invoke hjfy-pdflatex");
    assert!(
        out.status.success(),
        "hjfy-pdflatex failed:\n{}",
        String::from_utf8_lossy(&out.stdout)
    );

    // -draftmode should skip writing a PDF while still dumping prose.
    assert!(!dir.join("dump_main.pdf").exists());

    let jsonl = fs::read_to_string(&dump_path).expect("prose dump jsonl should be written");
    assert!(
        jsonl.contains("We propose FlashAttention for Low-Rank Adaptation (LoRA) in Schrodinger systems."),
        "missing expected abstract text:\n{jsonl}"
    );
    assert!(
        jsonl.contains("\"env\":\"abstract\""),
        "missing abstract env:\n{jsonl}"
    );
    assert!(
        jsonl.contains("\"file\":\"sec_intro.tex\""),
        "missing included file tag:\n{jsonl}"
    );
    assert!(
        jsonl.contains("We evaluate FlashAttention on efficient workflow benchmarks with <MATH> tokens."),
        "missing expected included prose with <MATH>:\n{jsonl}"
    );
    assert!(
        !jsonl.contains("internal_debug_fn"),
        "\\texttt identifier should be filtered:\n{jsonl}"
    );
    assert!(
        !jsonl.contains("SecretPhrase"),
        "dead \\iffalse branch leaked:\n{jsonl}"
    );
    assert!(
        !jsonl.contains("VerbatimSecretToken"),
        "verbatim environment leaked:\n{jsonl}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn e2e_auto_builds_cached_fmt_when_host_fmt_is_incompatible() {
    let dir = std::env::temp_dir().join("hjfy_e2e_auto_fmt_compat");
    let _ = fs::remove_dir_all(&dir);
    let fake_fmt_dir = dir.join("fake_old_texlive_fmt");
    // Include a space in the cache directory path to verify Windows/macOS paths with spaces.
    let cache_dir = dir.join("fmt cache dir");
    let work_dir = dir.join("work");
    fs::create_dir_all(&fake_fmt_dir).unwrap();
    fs::create_dir_all(&work_dir).unwrap();

    // Synthesize an incompatible pdflatex.fmt (valid magic + "pdftex", older pool checksum).
    let mut fake_fmt = Vec::new();
    fake_fmt.extend_from_slice(&1_462_916_184u32.to_be_bytes()); // "W2TX"
    fake_fmt.extend_from_slice(&8u32.to_be_bytes());
    fake_fmt.extend_from_slice(b"pdftex\0\0");
    fake_fmt.extend_from_slice(&123_456_789u32.to_be_bytes()); // mismatched pool checksum
    fake_fmt.resize(1024, 0);
    fs::write(fake_fmt_dir.join("pdflatex.fmt"), &fake_fmt).unwrap();

    fs::write(
        work_dir.join("compat.tex"),
        r#"\documentclass{article}
\begin{document}
自动兼容旧版格式测试 (Auto-fmt compatibility OK): $E = mc^2$。
\end{document}
"#,
    )
    .unwrap();

    // 1. Sanity check: with HJFY_NO_AUTO_FMT=1, reproduce the exact user error.
    let fail_out = Command::new(bin_path())
        .current_dir(&work_dir)
        .env("TEXFORMATS", &fake_fmt_dir)
        .env("HJFY_NO_AUTO_FMT", "1")
        .arg("-interaction=nonstopmode")
        .arg("compat.tex")
        .output()
        .expect("failed to invoke hjfy-pdflatex");
    assert!(
        !fail_out.status.success(),
        "expected format mismatch failure when HJFY_NO_AUTO_FMT=1"
    );
    let fail_stdout = String::from_utf8_lossy(&fail_out.stdout);
    assert!(
        fail_stdout.contains("strings are different"),
        "expected 'strings are different' error, got:\n{fail_stdout}"
    );

    // 2. Cold run with auto-fmt enabled: detects mismatch, builds private cache, compiles PDF.
    let cold_out = Command::new(bin_path())
        .current_dir(&work_dir)
        .env("TEXFORMATS", &fake_fmt_dir)
        .env("HJFY_FMT_CACHE_DIR", &cache_dir)
        .arg("-interaction=nonstopmode")
        .arg("compat.tex")
        .output()
        .expect("failed to invoke hjfy-pdflatex");
    let cold_stderr = String::from_utf8_lossy(&cold_out.stderr);
    assert!(
        cold_out.status.success(),
        "auto-fmt cold run failed:\nSTDOUT:\n{}\nSTDERR:\n{cold_stderr}",
        String::from_utf8_lossy(&cold_out.stdout)
    );
    assert!(
        cold_stderr.contains("building cached pdflatex.fmt"),
        "expected cold build notice on stderr, got:\n{cold_stderr}"
    );
    assert!(work_dir.join("compat.pdf").is_file());

    // 3. Warm run with same cache dir: reuses cached format without rebuilding.
    let _ = fs::remove_file(work_dir.join("compat.pdf"));
    let warm_out = Command::new(bin_path())
        .current_dir(&work_dir)
        .env("TEXFORMATS", &fake_fmt_dir)
        .env("HJFY_FMT_CACHE_DIR", &cache_dir)
        .arg("-interaction=nonstopmode")
        .arg("compat.tex")
        .output()
        .expect("failed to invoke hjfy-pdflatex");
    let warm_stderr = String::from_utf8_lossy(&warm_out.stderr);
    assert!(
        warm_out.status.success(),
        "auto-fmt warm run failed:\nSTDOUT:\n{}\nSTDERR:\n{warm_stderr}",
        String::from_utf8_lossy(&warm_out.stdout)
    );
    assert!(
        !warm_stderr.contains("building cached pdflatex.fmt"),
        "warm run should hit cached format without rebuilding:\n{warm_stderr}"
    );
    assert!(work_dir.join("compat.pdf").is_file());

    let _ = fs::remove_dir_all(&dir);
}
