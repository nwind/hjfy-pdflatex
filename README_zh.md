# hjfy-pdflatex

[English](README.md) | **简体中文**

[![CI](https://github.com/nwind/hjfy-pdflatex/actions/workflows/ci.yml/badge.svg)](https://github.com/nwind/hjfy-pdflatex/actions/workflows/ci.yml)
[![Release](https://github.com/nwind/hjfy-pdflatex/actions/workflows/release.yml/badge.svg)](https://github.com/nwind/hjfy-pdflatex/releases)
[![License: GPL-2.0-or-later](https://img.shields.io/badge/License-GPL--2.0--or--later-blue.svg)](LICENSE)

一款可直接替代 `pdflatex` 的命令行编译引擎，基于 **TeX Live 2026 `pdfTeX 1.40.29`** 与 Rust 核心扩展构建，提供**原生中日韩（CJK）排版支持**与**结构化 LaTeX → Word（`.docx`）导出**。

> `hjfy-pdflatex` 是 **[hjfy.top](https://hjfy.top)**（幻觉翻译）背后实际运行的 LaTeX 编译与格式转换引擎，已在数以万计的真实 arXiv 学术论文上完成生产环境验证。

---

## 为什么要做 `hjfy-pdflatex`？

95% 以上的英文学术论文（如 arXiv 预印本、IEEEtran、ACM、NeurIPS、ICML、CVPR、REVTeX 等模板）都是针对 `pdflatex` 编写的。当你需要直接编译包含中/日/韩文的翻译论文时，往往会陷入两难：

- 使用原生 **`pdflatex`**：直接遇到中文 UTF-8 报错，无法排版；
- 强行改用 **`XeLaTeX` / `LuaLaTeX` + `ctex` / `fontspec`**：极易触发 `[pdftex]` 驱动冲突、`microtype` 报错、`listings` 兼容问题、`\pdfinfo` / `\pdfximage` 失效、`T1` 与 `TU` 字体编码冲突等各种模板崩溃。

`hjfy-pdflatex` 在引擎底层解决了这个问题：**100% 保留原始 `pdfTeX 1.40.29` 的行为**，并直接二进制兼容本机 TeX Live 的 `pdflatex.fmt`，**无需修改 `.tex` 源码中的任何导言区**（不需要引入 `ctex`、`xeCJK` 或 `fontspec`），即可原生排版 CJK 文字，同时支持直接导出可编辑的 Word（`.docx`）文档。

| 能力对比 | 原生 `pdflatex` | `XeLaTeX` / `LuaLaTeX` + `ctex` | `hjfy-pdflatex` |
|---|---|---|---|
| 零源码侵入（不改 `.tex` 导言区） | 是 | 否（需注入 `ctex`/`fontspec`） | **是** |
| 原生中/日/韩文 UTF-8 排版 | 否 | 是 | **是** |
| 100% 兼容 `[pdftex]` / arXiv 论文模板 | 是 | 经常报错 | **是** |
| 直接导出可编辑 Word（`.docx`） | 否 | 否 | **是** |
| 直接复用本机 TeX Live `pdflatex.fmt` | 是 | 需独立格式文件 | **是** |

---

## 核心特性

### 1. 原生 CJK PDF 排版（零源码修改）
- **完全兼容 `pdflatex` 参数**：可直接替换 `pdflatex` 使用，支持 `-halt-on-error`、`-file-line-error`、`-interaction=nonstopmode`、`-output-directory`、`-jobname` 等所有常用参数。
- **选择性 UTF-8 拦截**：仅将中日韩文字（含扩展 A–H 区）、假名、谚文、中文标点及全角符号解码为原生原子节点；ASCII 与非 CJK 字符（如 `é`、`ü`、`—`、`±`、西里尔字母、`\DeclareUnicodeCharacter`）保持原样走 `utf8.def` / `T1` / `OT1` 链路。
- **自动继承字号与样式**：自动匹配当前 TeX 缩放字号与 LaTeX NFSS 样式（`\textbf`、`\textit`、`\textsf`、`\texttt`），自动发现 Noto CJK、TeX Live Fandol 及系统自带字体。
- **符合中文排版规范**：内置自动换行、避头尾禁则（kinsoku）以及中英文/公式之间的自动间距（glue）。
- **轻量紧凑的 PDF 嵌入**：支持 CFF OpenType（`/CIDFontType0C`）与 TrueType（`/FontFile2`）字形子集化嵌入、完整 `/ToUnicode` CMap（复制搜索无乱码）以及 `hyperref` 中文 PDF 书签自动 UTF-16BE 编码。

### 2. 结构化 LaTeX → Word（`.docx`）导出
- **原生 Word 可编辑公式（OMML）**：将行内公式与行间公式（包括 `amsmath` 的 `align`、`gather`、`split`、矩阵、分式、根号、上下标与定界符）转换为 Word 原生 OMML 公式，而非模糊的图片。
- **高保真文档结构**：保留章节标题层级、双栏/单栏布局、复杂表格（`multicolumn` / `multirow` / `booktabs`）、脚注、文献引用以及插图（内置纯 Rust PDF 矢量插图光栅化渲染）。
- **自动多轮编译与参考文献收敛**：导出 `.docx` 时自动执行多轮编译，并按需自动调用 `bibtex` / `biber`，确保交叉引用、目录和参考文献编号正确收敛。

---

## 环境要求

`hjfy-pdflatex` 是一个独立的二进制程序，运行时复用你电脑上已安装的 TeX Live 宏包与 `pdflatex.fmt`。

- **TeX Live**（`pdflatex` / `kpsewhich` 在系统 `PATH` 中）：
  - 在 **TeX Live 2026** 上直接复用系统 `pdflatex.fmt`；
  - 在**旧版 TeX Live**（如 Debian/Ubuntu `apt` 安装的发行版 TeX Live 或 TeX Live 2021–2025）上，首次运行会自动检测格式版本差异并生成一份私有缓存的 `pdflatex.fmt`，开箱即用且不污染系统原有 `pdflatex`。
- **CJK 字体**（可选：程序会自动搜索 TeX Live 自带的 Fandol 字体、Noto CJK 以及 macOS / Windows / Linux 系统字体）。

---

## 安装方式

### 方式一：下载预编译版本（推荐）

前往 [GitHub Releases](https://github.com/nwind/hjfy-pdflatex/releases) 页面下载对应平台的压缩包：

- **Linux**：`hjfy-pdflatex-<version>-linux-x86_64.tar.gz` / `linux-aarch64.tar.gz`
- **macOS**：`hjfy-pdflatex-<version>-macos-aarch64.tar.gz`（Apple Silicon）/ `macos-x86_64.tar.gz`（Intel）
- **Windows**：`hjfy-pdflatex-<version>-windows-x86_64.zip`

解压后将 `hjfy-pdflatex`（Windows 为 `hjfy-pdflatex.exe`）放入 `PATH` 目录即可使用：

```bash
# Linux / macOS 示例
tar -xzf hjfy-pdflatex-*-macos-aarch64.tar.gz
sudo mv hjfy-pdflatex /usr/local/bin/

# 验证安装
hjfy-pdflatex --version
```

> **macOS 提示**：如果系统 Gatekeeper 提示无法验证开发者，可执行一次：
> `xattr -d com.apple.quarantine /usr/local/bin/hjfy-pdflatex`

### 方式二：从源码编译

需要 Rust 工具链（edition 2024）、C/C++ 编译器（`clang` / `gcc`，Windows 下使用 MSYS2 `MINGW64`）、`curl`、`tar` 和 `make`。

```bash
git clone https://github.com/nwind/hjfy-pdflatex.git
cd hjfy-pdflatex

# 1. 下载 TeX Live 2026 源码并构建底层静态库（仅首次需要）
# 国内用户推荐使用清华镜像加速下载：
TL_SOURCE_URL=https://mirrors.tuna.tsinghua.edu.cn/CTAN/systems/texlive/Source/texlive-20260301-source.tar.xz \
  ./scripts/sync-pdftex-src.sh

# 2. 编译 Release 版本
cargo build --release --bin hjfy-pdflatex

# 3. （可选）运行单元测试与端到端测试
cargo test --workspace
```

编译产物位于 `target/release/hjfy-pdflatex`（Windows 为 `target/release/hjfy-pdflatex.exe`）。

---

## 使用指南

### 1. 直接编译含中文/日文/韩文的 LaTeX 为 PDF

像使用普通 `pdflatex` 一样运行即可，无需引入 `ctex`：

```bash
hjfy-pdflatex main.tex

# 推荐的非交互式编译参数
hjfy-pdflatex -halt-on-error -file-line-error -interaction=nonstopmode main.tex
```

以下最简 LaTeX 文件无需任何额外宏包即可直接编译：

```latex
\documentclass{article}
\usepackage{amsmath}
\begin{document}
\section{简介 (Introduction)}
这是一个无需加载 \texttt{ctex} 即可直接编译的中文公式：$E = mc^2$。
\end{document}
```

### 2. 直接将 LaTeX 转换为 Word（`.docx`）

支持在编译 PDF 的同时导出结构化 `.docx`，或仅导出 `.docx`：

```bash
# 编译 PDF 并导出 Word 文档（自动完成多轮编译及 bibtex/biber）
hjfy-pdflatex --hjfy-docx=paper.docx -interaction=nonstopmode main.tex

# 仅导出 Word 文档（默认输出为 main.docx，并清理中间 PDF）
hjfy-pdflatex --hjfy-docx-only -interaction=nonstopmode main.tex

# 强制转为单栏排版（适合将 IEEE/ACM 双栏论文转为便于阅读和批注的单栏 Word）
hjfy-pdflatex --hjfy-docx=paper.docx --hjfy-docx-single-column main.tex
```

#### DOCX 导出参数一览

| 命令行参数 | 环境变量 | 说明 |
|---|---|---|
| `--hjfy-docx <path>` | `HJFY_DOCX_OUT` | 开启结构化 `.docx` 导出并指定输出路径 |
| `--hjfy-docx-only` | — | 仅输出 `.docx`（未指定 `--hjfy-docx` 时默认为 `<jobname>.docx`） |
| `--hjfy-docx-single-column` | — | 将多栏排版展开为单栏 Word 流式布局 |
| `--hjfy-docx-no-raster` | — | 禁用 PDF 矢量插图的光栅化嵌入 |
| `--hjfy-no-multipass` | — | 禁用自动多轮编译与 `bibtex`/`biber`，仅执行单次编译 |

### 3. 自定义 CJK 字体、语言变体与缩放比例

所有 CJK 配置均支持命令行参数或环境变量：

| 命令行参数 | 环境变量 | 说明 |
|---|---|---|
| `--cjk-lang <lang>` | `HJFY_CJK_LANG` | 语言偏好：`zh-Hans`（简体中文，默认）、`zh-Hant`（繁体）、`ja`（日文）、`ko`（韩文） |
| `--cjk-scale <f64>` | `HJFY_CJK_SCALE` | 相对英文字号的视觉缩放比例（`0.5`–`1.5`，默认 `0.92`） |
| `--cjk-serif <path>` | `HJFY_CJK_SERIF` | 正文宋体/明体字体路径（`.otf`/`.ttf`/`.ttc`） |
| `--cjk-serif-bold <path>` | `HJFY_CJK_SERIF_BOLD` | 粗体宋体路径 |
| `--cjk-sans <path>` | `HJFY_CJK_SANS` | 无衬线黑体路径 |
| `--cjk-sans-bold <path>` | `HJFY_CJK_SANS_BOLD` | 粗体黑体路径 |
| `--cjk-mono <path>` | `HJFY_CJK_MONO` | 等宽字体路径 |
| `--cjk-italic <path>` | `HJFY_CJK_ITALIC` | 楷体/斜体路径（未指定时自动使用伪斜体） |

自定义字体示例：

```bash
hjfy-pdflatex \
  --cjk-lang zh-Hans \
  --cjk-serif /usr/share/fonts/opentype/noto/NotoSerifCJK-Regular.ttc \
  --cjk-serif-bold /usr/share/fonts/opentype/noto/NotoSerifCJK-Bold.ttc \
  paper.tex
```

### 4. 引擎级纯文本抽取（高级用法）

结合 `-draftmode`，可在不生成 PDF 的情况下按真实 TeX 宏展开结果流式导出正文段落 JSONL（含源文件、行号、环境与 `<MATH>` 占位符）：

```bash
hjfy-pdflatex -draftmode -interaction=nonstopmode --hjfy-dump-prose=prose.jsonl main.tex
```

---

## 常见问题

- **提示 `Fatal format file error; I'm stymied` 或找不到 `pdflatex.fmt`**：
  - 请确认本机已安装 TeX Live（包含 `pdflatex.ini` / `latex` 基础宏包），且 `kpsewhich` 在 `PATH` 中。
  - 当宿主机 TeX Live 低于 TeX Live 2026（`pdfTeX 1.40.29`）时，`hjfy-pdflatex` 会自动构建并缓存私有兼容的 `pdflatex.fmt`；可通过 `HJFY_FMT_CACHE_DIR` 指定缓存目录，或设置 `HJFY_NO_AUTO_FMT=1` 关闭该行为。
  - 如果本机同时安装了官方 TeX Live 2026 和发行版旧版 TeX Live，请将 TeX Live 2026 的 `bin` 目录放在 `PATH` 最前面以直接复用。
- **提示 `CJK font initialization failed` 或中文字符缺失**：
  - 请安装 TeX Live 的 Fandol 字体（`tlmgr install fandol`）或 Noto CJK 字体（Ubuntu/Debian：`sudo apt install fonts-noto-cjk`），或通过 `--cjk-serif` 手动指定字体文件路径。
- **在 macOS 上交叉编译 Linux `x86_64` 版本**：
  - 开发者可使用 `./scripts/build-linux-x86_64.sh` 配合 Zig（`brew install zig`）直接在 macOS 上交叉编译 Linux ELF 二进制。

---

## 参与贡献

欢迎提交 Issue、Bug 反馈和 Pull Request！贡献前请参阅 [CONTRIBUTING.md](CONTRIBUTING.md)。

---

## 开源协议与致谢

本项目采用 **GPL-2.0-or-later** 协议开源，完整条款见 [LICENSE](LICENSE)。

特别致谢：
- **pdfTeX 1.40.29** 与 **TeX Live 2026**（Hàn Thế Thành、Karl Berry 及 TeX Live 社区）
- `ttf-parser`、`subsetter`、`hayro`、`zip` 等优秀 Rust 开源库
