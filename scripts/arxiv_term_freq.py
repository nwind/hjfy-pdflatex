#!/usr/bin/env python3
"""Large-scale arXiv LaTeX term frequency & glossary candidate extractor.

Supports massive mixed-depth arXiv archive layouts such as:
  - <root>/2011/1111/1111.4482/src
  - <root>/astro-ph/astro-ph_9611174/src
  - <root>/2610.37509v3/src

Key design properties:
  1. Pruned directory walk: stops descending once a paper's `src/` dir is found,
     skipping `translate_zh_CN/`, `output/`, hidden directories, etc.
  2. Multi-version deduplication by base arXiv ID (keeps latest version only).
  3. Three extraction modes:
       - engine: uses `hjfy-pdflatex -draftmode --hjfy-dump-prose=...` in an
                 isolated temp output dir (zero writes to `src/`).
       - hybrid: tries `hjfy-pdflatex` first, falls back to static TeX cleaner
                 on timeout, non-pdflatex compiler, or sparse output.
       - static: fast pure-Python LaTeX prose cleaner (for 100k+ scale sweeps).
  4. Constant-memory aggregation via sorted gzipped TSV shards + K-way external
     merge, with SQLite checkpointing (`--resume`) for safe restarts.
  5. Zero-bloat `contexts`: stores only up to 3 integer paper IDs during Pass 1
     and backfills bounded snippets (e.g. <=2 snippets, <=160 chars) in Pass 2
     exclusively for the final Top-K glossary candidates.
"""

from __future__ import annotations

import argparse
import collections
import concurrent.futures
import csv
import gzip
import heapq
import json
import math
import os
import re
import shutil
import signal
import sqlite3
import subprocess
import sys
import tempfile
import time
from dataclasses import dataclass
from pathlib import Path
from typing import Dict, Iterable, Iterator, List, Optional, Sequence, Set, Tuple

# ---------------------------------------------------------------------------
# Constants & Stopword Tables
# ---------------------------------------------------------------------------

PRUNE_DIR_NAMES = frozenset({
    "translate_zh_CN",
    "translate_zh_TW",
    "translate_ja",
    "translate_ko",
    "output",
    "target",
    "tmp",
    "__pycache__",
    ".git",
    "node_modules",
})

SKIP_SRC_SUBDIRS = frozenset({
    "figures",
    "figure",
    "figs",
    "fig",
    "images",
    "image",
    "imgs",
    "img",
    "logo",
    "logos",
    "plots",
    "media",
    "assets",
})

NON_PROSE_ENVS = frozenset({
    "verbatim",
    "verbatim*",
    "Verbatim",
    "BVerbatim",
    "LVerbatim",
    "alltt",
    "lstlisting",
    "minted",
    "code",
    "thebibliography",
    "tikzpicture",
    "pgfpicture",
    "filecontents",
    "filecontents*",
    "comment",
})

MATH_ENVS = frozenset({
    "equation",
    "equation*",
    "align",
    "align*",
    "gather",
    "gather*",
    "multline",
    "multline*",
    "eqnarray",
    "eqnarray*",
    "flalign",
    "flalign*",
    "alignat",
    "alignat*",
    "math",
    "displaymath",
})

# Commands whose arguments are non-prose identifiers/paths/metadata.
SKIP_ARG_COMMANDS: Dict[str, int] = {
    "cite": 1,
    "citep": 1,
    "citet": 1,
    "citealp": 1,
    "citealt": 1,
    "citeauthor": 1,
    "citeyear": 1,
    "autocite": 1,
    "parencite": 1,
    "textcite": 1,
    "nocite": 1,
    "ref": 1,
    "eqref": 1,
    "pageref": 1,
    "autoref": 1,
    "nameref": 1,
    "cref": 1,
    "Cref": 1,
    "vref": 1,
    "label": 1,
    "includegraphics": 1,
    "url": 1,
    "nolinkurl": 1,
    "texttt": 1,
    "lstinline": 1,
    "begin": 1,
    "end": 1,
    "usepackage": 1,
    "RequirePackage": 1,
    "documentclass": 1,
    "input": 1,
    "include": 1,
    "bibliography": 1,
    "bibliographystyle": 1,
    "addbibresource": 1,
    "hspace": 1,
    "vspace": 1,
    "phantom": 1,
    "hphantom": 1,
    "vphantom": 1,
    "color": 1,
    "pagecolor": 1,
    "setlength": 2,
    "addtolength": 2,
    "setcounter": 2,
    "addtocounter": 2,
    "definecolor": 3,
    "author": 1,
    "affiliation": 1,
    "affil": 1,
    "email": 1,
    "orcid": 1,
    "address": 1,
    "inst": 1,
    "thanks": 1,
    "graphicspath": 1,
    "hypersetup": 1,
    "tikzset": 1,
    "pgfplotsset": 1,
    "DeclareMathOperator": 2,
    "newtheorem": 2,
    "newcommand": 2,
    "renewcommand": 2,
    "providecommand": 2,
    "NewDocumentCommand": 3,
    "RenewDocumentCommand": 3,
    "DeclareRobustCommand": 2,
    "columntype": 2,
    "newcolumntype": 2,
    "multicolumn": 2,  # 3rd arg is text, handled by keeping remaining text
    "multirow": 2,
}

# Commands where 1st arg is metadata/URL/color and 2nd arg is prose.
SKIP_FIRST_KEEP_SECOND_COMMANDS = frozenset({
    "href",
    "textcolor",
    "colorbox",
    "hyperref",
    "scalebox",
    "resizebox",
})

GENERAL_STOPWORDS = frozenset({
    "a", "about", "above", "across", "after", "again", "against", "all", "almost",
    "alone", "along", "already", "also", "although", "always", "am", "among",
    "amongst", "an", "and", "another", "any", "anyone", "anything", "anywhere",
    "are", "around", "as", "at", "back", "based", "be", "became", "because", "become",
    "becomes", "becoming", "been", "before", "behind", "being", "below", "beside",
    "besides", "between", "beyond", "both", "but", "by", "can", "cannot", "could",
    "did", "do", "does", "doing", "done", "down", "during", "each", "either",
    "else", "enough", "etc", "even", "ever", "every", "everyone", "everything",
    "everywhere", "few", "for", "from", "further", "get", "gets", "getting",
    "given", "go", "goes", "going", "got", "had", "has", "have", "having", "he",
    "hence", "her", "here", "hereafter", "hereby", "herein", "hers", "herself",
    "him", "himself", "his", "how", "however", "i", "ie", "if", "in", "indeed",
    "instead", "into", "is", "it", "its", "itself", "just", "keep", "keeps",
    "kept", "last", "latter", "least", "less", "let", "like", "likely", "made",
    "make", "makes", "making", "many", "may", "maybe", "me", "meanwhile", "might",
    "more", "moreover", "most", "mostly", "much", "must", "my", "myself", "namely",
    "near", "neither", "never", "nevertheless", "new", "next", "no", "nobody",
    "none", "nor", "not", "nothing", "now", "nowhere", "of", "off", "often", "on",
    "once", "one", "only", "onto", "or", "other", "others", "otherwise", "our",
    "ours", "ourselves", "out", "over", "own", "per", "perhaps", "put", "quite",
    "rather", "re", "really", "regarding", "same", "say", "says", "see", "seem",
    "seemed", "seeming", "seems", "seen", "several", "shall", "she", "should",
    "since", "so", "some", "somehow", "someone", "something", "sometime",
    "sometimes", "somewhere", "still", "such", "take", "taken", "takes", "taking",
    "than", "that", "the", "their", "theirs", "them", "themselves", "then",
    "thence", "there", "thereafter", "thereby", "therefore", "therein", "thereupon",
    "these", "they", "thing", "things", "think", "this", "those", "though",
    "three", "through", "throughout", "thru", "thus", "to", "together", "too",
    "toward", "towards", "two", "under", "unless", "until", "up", "upon", "us",
    "use", "used", "uses", "using", "various", "very", "via", "was", "way", "ways",
    "we", "well", "were", "what", "whatever", "when", "whence", "whenever", "where",
    "whereafter", "whereas", "whereby", "wherein", "whereupon", "wherever",
    "whether", "which", "while", "whither", "who", "whoever", "whole", "whom",
    "whose", "why", "will", "with", "within", "without", "would", "yet", "you",
    "your", "yours", "yourself", "yourselves",
})

ACADEMIC_STOPWORDS = frozenset({
    "abstract", "acknowledgment", "acknowledgments", "acknowledgement",
    "acknowledgements", "al", "appendix", "appendices", "approach", "approaches",
    "article", "assume", "assumed", "assuming", "author", "authors", "case",
    "cases", "chapter", "compare", "compared", "comparing", "comparison",
    "conclusion", "conclusions", "consider", "considered", "considering",
    "corresponding", "demonstrate", "demonstrated", "demonstrates", "describe",
    "described", "describes", "detail", "details", "different", "discuss",
    "discussed", "discussion", "due", "eg", "eq", "eqs", "equation", "equations",
    "et", "evaluate", "evaluated", "evaluating", "evaluation", "example",
    "examples", "exist", "existing", "experiment", "experimental", "experiments",
    "fig", "figs", "figure", "figures", "final", "finally", "find", "finding",
    "findings", "first", "follow", "followed", "following", "follows", "found",
    "furthermore", "general", "generally", "give", "gives", "good", "great",
    "hand", "high", "higher", "highest", "illustrate", "illustrated", "illustrates",
    "important", "improve", "improved", "improvement", "improvements", "improves",
    "include", "included", "includes", "including", "increase", "increased",
    "increases", "increasing", "indicate", "indicated", "indicates", "initial",
    "interesting", "introduce", "introduced", "introduces", "introduction",
    "investigate", "investigated", "issue", "issues", "key", "known", "large",
    "larger", "largest", "left", "level", "levels", "line", "lines", "list",
    "literature", "long", "low", "lower", "lowest", "main", "mainly", "major",
    "manner", "measure", "measured", "method", "methodology", "methods", "need",
    "needed", "note", "noted", "number", "numbers", "observe", "observed",
    "obtain", "obtained", "obtaining", "order", "original", "overview", "page",
    "paper", "papers", "part", "particular", "particularly", "parts", "perform",
    "performance", "performed", "performing", "point", "points", "possible",
    "present", "presented", "presenting", "presents", "previous", "previously",
    "problem", "problems", "procedure", "process", "property", "properties",
    "propose", "proposed", "proposes", "provide", "provided", "provides",
    "purpose", "question", "recent", "recently", "reduce", "reduced", "reduces",
    "ref", "reference", "references", "refs", "related", "relation", "relative",
    "remark", "report", "reported", "require", "required", "requires", "research",
    "respectively", "result", "resulting", "results", "review", "right", "role",
    "sec", "second", "section", "sections", "set", "sets", "setting", "settings",
    "setup", "show", "showed", "showing", "shown", "shows", "significant",
    "significantly", "similar", "similarly", "simple", "single", "size", "small",
    "smaller", "smallest", "solution", "solutions", "source", "specific",
    "specifically", "standard", "start", "state", "step", "steps", "strong",
    "structure", "studied", "studies", "study", "subsec", "subsection",
    "subsections", "summary", "support", "system", "systems", "tab", "table",
    "tables", "tabs", "technique", "techniques", "term", "terms", "test", "tests",
    "text", "thank", "thanks", "theorem", "third", "time", "times", "total",
    "true", "type", "types", "typical", "typically", "understand", "understanding",
    "useful", "usual", "usually", "value", "values", "version", "view", "work",
    "works", "yield", "yields",
})

ACRONYM_CONNECTOR_WORDS = frozenset({
    "of", "for", "the", "and", "in", "from", "to", "with", "on", "by", "a", "an",
    "at", "as", "into", "over", "via", "through", "under", "using", "based",
})

IRREGULAR_PLURALS = {
    "matrices": "matrix",
    "indices": "index",
    "vertices": "vertex",
    "analyses": "analysis",
    "axes": "axis",
    "hypotheses": "hypothesis",
    "bases": "basis",
    "criteria": "criterion",
    "phenomena": "phenomenon",
    "spectra": "spectrum",
    "optima": "optimum",
    "maxima": "maximum",
    "minima": "minimum",
    "formulae": "formula",
    "radii": "radius",
    "nuclei": "nucleus",
    "foci": "focus",
    "loci": "locus",
    "stimuli": "stimulus",
    "vortices": "vortex",
    "ellipses": "ellipse",
    "syntheses": "synthesis",
    "parentheses": "parenthesis",
    "diagnoses": "diagnosis",
    "theses": "thesis",
    "equilibria": "equilibrium",
    "strata": "stratum",
    "quanta": "quantum",
    "nebulae": "nebula",
    "supernovae": "supernova",
    "galaxies": "galaxy",
    "binaries": "binary",
    "hierarchies": "hierarchy",
}

SINGULAR_S_EXCEPTIONS = frozenset({
    "bias", "loss", "lens", "higgs", "chaos", "cosmos", "atlas", "corpus",
    "focus", "status", "radius", "nucleus", "torus", "genus", "modulus",
    "calculus", "consensus", "apparatus", "stimulus", "abacus", "locus",
    "series", "species", "basis", "axis", "analysis", "thesis", "hypothesis",
    "synthesis", "diagnosis", "crisis", "ellipse", "physics", "optics",
    "dynamics", "mechanics", "kinematics", "statistics", "mathematics",
    "acoustics", "thermodynamics", "electrodynamics", "hydrodynamics",
    "aerodynamics", "astrophysics", "biophysics", "geophysics", "linguistics",
    "semantics", "robotics", "electronics", "photonics", "plasmonics",
    "spintronics", "genomics", "proteomics", "bioinformatics", "heuristics",
    "metrics", "diagnostics", "logistics", "economics", "ergonomics",
    "gauss", "bayes", "stokes", "dirac", "boltzmann", "laplace", "poisson",
    "markov", "hilbert", "fourier", "lagrange", "hamilton", "noether",
    "einstein", "maxwell", "planck", "fermi", "bose", "heisenberg",
    "schrodinger", "dirichlet", "cauchy", "riemann", "euler", "newton",
    "kepler", "hubble", "doppler", "compton", "chandra", "fermilab",
    "keras", "pandas", "numpy", "pytorch", "cuda", "blas", "atlas", "cms",
    "mnist", "cifar", "imagenet", "msmarco", "squad", "glue", "superglue",
    "logits", "weights", "embeddings", "parameters", "hyperparameters",
})

# Regexes
RE_ARXIV_MODERN = re.compile(r"(\d{4}\.\d{4,5})(?:v(\d+))?$")
RE_ARXIV_LEGACY = re.compile(r"([a-z\-]+(?:\.[A-Z]{2})?)[/_](\d{7})(?:v(\d+))?$")
RE_TOKEN = re.compile(
    r"(?:[A-Za-z][A-Za-z0-9]*(?:-[A-Za-z0-9]+)*|[0-9]+[A-Za-z]+(?:-[A-Za-z0-9]+)*)"
)
RE_CHUNK_SPLIT = re.compile(r"<MATH>|[\n\r.!?;:,()\[\]{}\"“”‘’—–|/\\]+")
RE_ACRONYM_PAIR = re.compile(
    r"\b([A-Za-z][A-Za-z0-9\-]*(?:\s+[A-Za-z][A-Za-z0-9\-]*){1,8})\s*\(([A-Z][A-Za-z0-9\-]{1,10}s?)\)"
)
RE_DOC_CLASS = re.compile(r"(?m)^[^%\n]*\\documentclass\b")
RE_BEGIN_DOC = re.compile(r"(?m)^[^%\n]*\\begin\s*\{document\}")
RE_NON_PDFLATEX_HINT = re.compile(r"(?m)^[^%\n]*\\usepackage(?:\[[^\]]*\])?\{(?:fontspec|xeCJK|unicode-math|polyglossia)\}")
RE_ZERO_ARG_MACRO = re.compile(
    r"\\(?:re)?newcommand\*?\s*\{\\([A-Za-z]+)\}\s*(?:\[0\])?\s*\{([^{}\\]{2,64})\}"
)
RE_DEF_MACRO = re.compile(r"\\def\\([A-Za-z]+)\s*\{([^{}\\]{2,64})\}")
RE_LATEX_PUNCT_ACCENT = re.compile(r"\\[\"'`^~=.](?:\{([A-Za-z])\}|\s*([A-Za-z]))")
RE_LATEX_ALPHA_ACCENT = re.compile(r"\\[uvHcdbkr](?:\{([A-Za-z])\}|\s+([A-Za-z])\b)")
RE_INLINE_MATH = re.compile(
    r"\$\$.*?\$\$|\\\[.*?\\\]|\\\(.*?\\\)|(?<!\\)\$(?:\\.|[^$\\\n]|\n(?!\n)){1,2000}\$",
    re.DOTALL,
)
RE_COMMENT_LINE = re.compile(r"(?<!\\)%[^\n]*")
RE_IFFALSE = re.compile(r"\\iffalse\b.*?\\fi\b", re.DOTALL)
RE_VERB = re.compile(r"\\verb\*?(.)(?:.*?)\1")

# ---------------------------------------------------------------------------
# Data Structures
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class PaperEntry:
    base_id: str
    version: int
    rel_path: str
    paper_dir: Path
    src_dir: Path
    authors: Tuple[str, ...]


@dataclass
class PaperWorkResult:
    paper_idx: int
    base_id: str
    status: str
    mode: str
    tex_count: int
    seg_count: int
    token_count: int
    elapsed_ms: int
    error: str
    # term_key -> (kind, tf, abstract_hits, Counter(surface), paper_idx)
    terms: Dict[str, Tuple[str, int, int, Dict[str, int]]]
    # (abbr, exp_canon) -> (tf, best_exp_surface)
    acronyms: Dict[Tuple[str, str], Tuple[int, str]]


# ---------------------------------------------------------------------------
# Directory Discovery & Deduplication
# ---------------------------------------------------------------------------


def parse_arxiv_id(raw: str) -> Tuple[str, int]:
    """Extract normalized (base_id, version_num) from metadata URL or dir name."""
    s = raw.strip()
    if "/abs/" in s:
        s = s.split("/abs/", 1)[1]
    s = s.strip("/")
    m = RE_ARXIV_MODERN.search(s)
    if m:
        return m.group(1), int(m.group(2) or 0)
    m = RE_ARXIV_LEGACY.search(s)
    if m:
        return f"{m.group(1)}/{m.group(2)}", int(m.group(3) or 0)
    # Fallback: strip trailing vN if present
    m_v = re.match(r"^(.*?)v(\d+)$", s)
    if m_v:
        return m_v.group(1), int(m_v.group(2))
    return s, 0


def read_paper_metadata(paper_dir: Path) -> Tuple[Optional[str], int, Tuple[str, ...]]:
    meta_path = paper_dir / "metadata.json"
    if not meta_path.is_file():
        return None, 0, ()
    try:
        data = json.loads(meta_path.read_text(encoding="utf-8", errors="replace"))
    except Exception:
        return None, 0, ()
    raw_id = data.get("id")
    base_id = None
    ver = 0
    if isinstance(raw_id, str) and raw_id.strip():
        base_id, ver = parse_arxiv_id(raw_id)
    raw_ver = data.get("version")
    if isinstance(raw_ver, str):
        m = re.search(r"(\d+)", raw_ver)
        if m:
            ver = max(ver, int(m.group(1)))
    surnames: List[str] = []
    authors = data.get("author")
    if isinstance(authors, list):
        for item in authors:
            name = item.get("name", "") if isinstance(item, dict) else str(item)
            parts = [p.strip(".,") for p in name.split() if p.strip(".,")]
            if parts:
                last = parts[-1].lower()
                if len(last) >= 3 and last.isalpha():
                    surnames.append(last)
    return base_id, ver, tuple(dict.fromkeys(surnames))


def discover_papers(root: Path, max_depth: int = 4) -> List[PaperEntry]:
    """Pruned recursive walk finding all paper directories containing `src/`."""
    found: Dict[str, PaperEntry] = {}
    root = root.resolve()

    def _walk(cur: Path, depth: int) -> None:
        if depth > max_depth:
            return
        try:
            entries = list(os.scandir(cur))
        except OSError:
            return

        has_src_dir = False
        subdirs: List[os.DirEntry[str]] = []
        for entry in entries:
            name = entry.name
            if name.startswith(".") or name in PRUNE_DIR_NAMES:
                continue
            try:
                is_dir = entry.is_dir(follow_symlinks=False)
            except OSError:
                continue
            if not is_dir:
                continue
            if name == "src":
                has_src_dir = True
            else:
                subdirs.append(entry)

        if has_src_dir:
            src_dir = cur / "src"
            rel = str(cur.relative_to(root)) if cur != root else "."
            meta_id, meta_ver, authors = read_paper_metadata(cur)
            if meta_id:
                base_id, ver = meta_id, meta_ver
            else:
                base_id, ver = parse_arxiv_id(cur.name)
            candidate = PaperEntry(
                base_id=base_id,
                version=ver,
                rel_path=rel,
                paper_dir=cur,
                src_dir=src_dir,
                authors=authors,
            )
            prev = found.get(base_id)
            if prev is None or (candidate.version, candidate.rel_path) > (prev.version, prev.rel_path):
                found[base_id] = candidate
            # Prune! Do NOT descend into translate_zh_CN/, output/, etc.
            return

        for sub in subdirs:
            _walk(Path(sub.path), depth + 1)

    _walk(root, 0)

    # Fallback: user pointed directly at a folder containing .tex files without `src/`
    if not found:
        tex_files = list(root.glob("*.tex"))
        if tex_files:
            base_id, ver = parse_arxiv_id(root.name)
            found[base_id] = PaperEntry(
                base_id=base_id,
                version=ver,
                rel_path=".",
                paper_dir=root,
                src_dir=root,
                authors=(),
            )

    return sorted(found.values(), key=lambda p: (p.rel_path, p.base_id))


# ---------------------------------------------------------------------------
# Entrypoint Detection inside src/
# ---------------------------------------------------------------------------


def list_src_tex_files(src_dir: Path) -> List[Path]:
    tex_files: List[Path] = []
    for dirpath, dirnames, filenames in os.walk(src_dir):
        dirnames[:] = [
            d for d in dirnames
            if not d.startswith(".") and d.lower() not in SKIP_SRC_SUBDIRS
        ]
        for fname in filenames:
            if fname.startswith("."):
                continue
            if fname.lower().endswith(".tex"):
                tex_files.append(Path(dirpath) / fname)
    tex_files.sort()
    return tex_files


def detect_main_tex(src_dir: Path, tex_files: List[Path], base_id: str) -> Tuple[Optional[Path], Optional[str]]:
    """Return (main_tex_path, declared_compiler_or_none)."""
    readme_json = src_dir / "00README.json"
    declared_compiler: Optional[str] = None
    if readme_json.is_file():
        try:
            meta = json.loads(readme_json.read_text(encoding="utf-8", errors="replace"))
            proc = meta.get("process")
            if isinstance(proc, dict) and isinstance(proc.get("compiler"), str):
                declared_compiler = proc["compiler"].lower()
            sources = meta.get("sources")
            if isinstance(sources, list):
                for item in sources:
                    if isinstance(item, dict) and item.get("usage") == "toplevel":
                        fn = item.get("filename")
                        if isinstance(fn, str):
                            cand = src_dir / fn
                            if cand.is_file() and cand.suffix.lower() == ".tex":
                                return cand, declared_compiler
        except Exception:
            pass

    if not tex_files:
        return None, declared_compiler

    scored: List[Tuple[int, str, Path]] = []
    stem_id = base_id.replace("/", "_")
    for p in tex_files:
        try:
            head = p.read_text(encoding="utf-8", errors="replace")[:32768]
        except OSError:
            continue
        if not (RE_DOC_CLASS.search(head) and RE_BEGIN_DOC.search(head)):
            continue
        score = 0
        if p.parent == src_dir:
            score += 50
        low = p.stem.lower()
        if low in ("main", "paper", "ms", "manuscript", "article", "arxiv"):
            score += 30
        elif stem_id and stem_id.lower() in low:
            score += 20
        if "supp" in low or "appendix" in low or "rebuttal" in low:
            score -= 25
        scored.append((score, str(p), p))

    if not scored:
        return None, declared_compiler
    scored.sort(key=lambda x: (-x[0], x[1]))
    return scored[0][2], declared_compiler


# ---------------------------------------------------------------------------
# Extraction Backend A: Engine (`hjfy-pdflatex --hjfy-dump-prose`)
# ---------------------------------------------------------------------------


def extract_segments_engine(
    src_dir: Path,
    main_tex: Path,
    pdflatex_bin: str,
    timeout_sec: float,
) -> Tuple[List[Tuple[str, str, str]], Optional[str]]:
    """Run hjfy-pdflatex in draftmode inside an isolated temp output dir."""
    rel_main = str(main_tex.relative_to(src_dir))
    with tempfile.TemporaryDirectory(prefix="hjfy_tf_") as tmp_dir:
        dump_path = Path(tmp_dir) / "prose.jsonl"
        cmd = [
            pdflatex_bin,
            "-draftmode",
            "-interaction=nonstopmode",
            "-no-shell-escape",
            f"-output-directory={tmp_dir}",
            f"--hjfy-dump-prose={dump_path}",
            rel_main,
        ]
        env = os.environ.copy()
        env.setdefault("max_print_line", "1000")
        try:
            proc = subprocess.run(
                cmd,
                cwd=str(src_dir),
                stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                timeout=timeout_sec,
                env=env,
            )
        except subprocess.TimeoutExpired:
            return [], f"timeout>{timeout_sec}s"
        except OSError as exc:
            return [], f"spawn_err:{exc}"

        if not dump_path.is_file():
            return [], f"no_dump(rc={proc.returncode})"

        segments: List[Tuple[str, str, str]] = []
        try:
            with dump_path.open("r", encoding="utf-8", errors="replace") as fh:
                for line in fh:
                    line = line.strip()
                    if not line:
                        continue
                    try:
                        obj = json.loads(line)
                    except json.JSONDecodeError:
                        continue
                    text = obj.get("text", "")
                    if not text:
                        continue
                    segments.append((
                        str(obj.get("file", rel_main)),
                        str(obj.get("env", "document")),
                        text,
                    ))
        except OSError as exc:
            return [], f"read_dump_err:{exc}"

        return segments, None if proc.returncode == 0 else f"rc={proc.returncode}"


# ---------------------------------------------------------------------------
# Extraction Backend B: Static LaTeX Prose Cleaner
# ---------------------------------------------------------------------------


def _skip_balanced(text: str, pos: int, open_ch: str, close_ch: str) -> int:
    n = len(text)
    if pos >= n or text[pos] != open_ch:
        return pos
    depth = 0
    i = pos
    while i < n:
        ch = text[i]
        if ch == "\\":
            i += 2
            continue
        if ch == open_ch:
            depth += 1
        elif ch == close_ch:
            depth -= 1
            if depth == 0:
                return i + 1
        i += 1
    return n


def _strip_environments(text: str) -> str:
    """Remove non-prose environments and replace math environments with <MATH>."""
    out: List[str] = []
    n = len(text)
    i = 0
    begin_re = re.compile(r"\\begin\s*\{([^}]+)\}")
    while i < n:
        m = begin_re.search(text, i)
        if not m:
            out.append(text[i:])
            break
        env_name = m.group(1).strip()
        if env_name in NON_PROSE_ENVS or env_name in MATH_ENVS:
            out.append(text[i : m.start()])
            end_pat = re.compile(r"\\end\s*\{" + re.escape(env_name) + r"\}")
            end_m = end_pat.search(text, m.end())
            if env_name in MATH_ENVS:
                out.append(" <MATH> ")
            else:
                out.append("\n")
            i = end_m.end() if end_m else n
        else:
            out.append(text[i : m.end()])
            i = m.end()
    return "".join(out)


def _strip_commands(text: str) -> str:
    """Walk LaTeX text, dropping non-prose command args and unwrapping prose wrappers."""
    out: List[str] = []
    n = len(text)
    i = 0
    while i < n:
        ch = text[i]
        if ch != "\\":
            if ch in "{}":
                out.append(" ")
            else:
                out.append(ch)
            i += 1
            continue

        # Backslash escape
        if i + 1 >= n:
            break
        nxt = text[i + 1]
        if nxt == "\\":
            out.append("\n")
            i += 2
            continue
        if not nxt.isalpha():
            # Escaped punctuation: \%, \_, \&, \$, \#, \, \; \! \space
            if nxt in "%_&$#":
                out.append(" ")
            elif nxt in " ,;:!~":
                out.append(" ")
            i += 2
            continue

        # Read macro name
        j = i + 1
        while j < n and text[j].isalpha():
            j += 1
        cmd = text[i + 1 : j]
        if j < n and text[j] == "*":
            j += 1

        # Skip whitespace after command
        k = j
        while k < n and text[k] in " \t":
            k += 1

        if cmd in SKIP_FIRST_KEEP_SECOND_COMMANDS:
            # Skip optional [...] args, skip 1st {...}, let 2nd {...} be emitted naturally
            while k < n and text[k] == "[":
                k = _skip_balanced(text, k, "[", "]")
                while k < n and text[k] in " \t":
                    k += 1
            if k < n and text[k] == "{":
                k = _skip_balanced(text, k, "{", "}")
            out.append(" ")
            i = k
            continue

        skip_n = SKIP_ARG_COMMANDS.get(cmd)
        if skip_n is not None:
            for _ in range(skip_n):
                while k < n and text[k] in " \t":
                    k += 1
                while k < n and text[k] == "[":
                    k = _skip_balanced(text, k, "[", "]")
                    while k < n and text[k] in " \t":
                        k += 1
                if k < n and text[k] == "{":
                    k = _skip_balanced(text, k, "{", "}")
            out.append(" ")
            i = k
            continue

        # For prose commands (\section, \textbf, \caption, etc.), drop optional [...] arg
        # and let the {...} body flow into output.
        if cmd in (
            "section", "subsection", "subsubsection", "paragraph", "subparagraph",
            "chapter", "caption", "title", "item", "footnote",
        ):
            while k < n and text[k] == "[":
                k = _skip_balanced(text, k, "[", "]")
                while k < n and text[k] in " \t":
                    k += 1
            out.append("\n" if cmd != "footnote" else " ")
            i = k
            continue

        # Unknown macro: drop macro name itself, leave space so adjacent tokens don't glue.
        out.append(" ")
        i = j

    return "".join(out)


def clean_tex_source_static(raw: str, macros: Dict[str, str], filename: str) -> List[Tuple[str, str, str]]:
    """Clean a single `.tex` file into `(file, env, text)` prose segments."""
    text = RE_COMMENT_LINE.sub("", raw)
    text = RE_IFFALSE.sub("", text)
    text = RE_VERB.sub(" ", text)

    # Extract \title{...} from preamble if present before stripping preamble
    segments: List[Tuple[str, str, str]] = []
    m_doc = RE_BEGIN_DOC.search(text)
    if m_doc:
        preamble = text[: m_doc.start()]
        m_title = re.search(r"\\title(?:\[[^\]]*\])?\s*\{", preamble)
        if m_title:
            t_start = m_title.end() - 1
            t_end = _skip_balanced(preamble, t_start, "{", "}")
            raw_title = preamble[t_start + 1 : max(t_start + 1, t_end - 1)]
            cleaned_title = _finalize_static_chunk(raw_title, macros)
            if cleaned_title:
                segments.append((filename, "title", cleaned_title))
        text = text[m_doc.end() :]
        end_doc = text.find("\\end{document}")
        if end_doc != -1:
            text = text[:end_doc]

    # Split out abstract blocks so env="abstract" is preserved
    abs_re = re.compile(r"\\begin\s*\{abstract\}(.*?)\\end\s*\{abstract\}", re.DOTALL)
    pos = 0
    parts: List[Tuple[str, str]] = []
    for m in abs_re.finditer(text):
        if m.start() > pos:
            parts.append(("document", text[pos : m.start()]))
        parts.append(("abstract", m.group(1)))
        pos = m.end()
    if pos < len(text):
        parts.append(("document", text[pos:]))

    for env, chunk in parts:
        cleaned = _finalize_static_chunk(chunk, macros)
        if not cleaned:
            continue
        for para in re.split(r"\n\s*\n+", cleaned):
            para_norm = " ".join(para.split())
            if para_norm and para_norm != "<MATH>":
                segments.append((filename, env, para_norm))

    return segments


def _finalize_static_chunk(chunk: str, macros: Dict[str, str]) -> str:
    s = _strip_environments(chunk)
    s = RE_INLINE_MATH.sub(" <MATH> ", s)
    if macros:
        # Substitute simple 0-arg user macros like \ours -> FlashAttention
        s = re.sub(
            r"\\([A-Za-z]+)(?![A-Za-z])",
            lambda m: macros[m.group(1)] if m.group(1) in macros else m.group(0),
            s,
        )
    s = RE_LATEX_PUNCT_ACCENT.sub(lambda m: m.group(1) or m.group(2) or "", s)
    s = RE_LATEX_ALPHA_ACCENT.sub(lambda m: m.group(1) or m.group(2) or "", s)
    s = s.replace("~", " ").replace("---", " — ").replace("--", " – ")
    s = _strip_commands(s)
    # Clean stray TeX quotes (`` and '') for cleaner snippets
    s = s.replace("``", '"').replace("''", '"')
    return s


def collect_simple_macros(tex_files: Sequence[Path]) -> Dict[str, str]:
    macros: Dict[str, str] = {}
    for p in tex_files:
        try:
            content = p.read_text(encoding="utf-8", errors="replace")[:65536]
        except OSError:
            continue
        content = RE_COMMENT_LINE.sub("", content)
        for rx in (RE_ZERO_ARG_MACRO, RE_DEF_MACRO):
            for m in rx.finditer(content):
                name = m.group(1)
                val = " ".join(m.group(2).split())
                if len(name) >= 2 and val and any(c.isalpha() for c in val):
                    macros[name] = val
    return macros


def extract_segments_static(src_dir: Path, tex_files: Sequence[Path]) -> List[Tuple[str, str, str]]:
    macros = collect_simple_macros(tex_files)
    segments: List[Tuple[str, str, str]] = []
    for p in tex_files:
        try:
            raw = p.read_text(encoding="utf-8", errors="replace")
        except OSError:
            continue
        rel = str(p.relative_to(src_dir))
        segments.extend(clean_tex_source_static(raw, macros, rel))
    return segments


# ---------------------------------------------------------------------------
# Tokenization, Acronym Detection & Term Extraction
# ---------------------------------------------------------------------------


def classify_token(tok: str) -> str:
    """Classify surface token into acronym / camel_or_model / hyphenated / word."""
    has_digit = any(c.isdigit() for c in tok)
    has_hyphen = "-" in tok
    upper_count = sum(1 for c in tok if c.isupper())
    alpha_count = sum(1 for c in tok if c.isalpha())

    if alpha_count == 0:
        return "other"

    # Acronym: e.g. LLM, LLMs, CMB, LHC, KV, RLHF, DPO (2..8 uppercase letters; avoids ALL-CAPS section headers)
    if not has_hyphen and not has_digit:
        base_len = len(tok) - (1 if tok.endswith("s") else 0)
        if 2 <= base_len <= 8 and upper_count >= 2 and (
            tok.isupper()
            or (tok.endswith("s") and tok[:-1].isupper())
            or (tok.endswith("es") and len(tok) >= 4 and tok[:-2].isupper())
        ):
            return "acronym"

    # CamelCase or model/version identifier: LayerNorm, FlashAttention, ResNet-50, GPT-4, LoRA, 3D
    if has_digit and alpha_count >= 1:
        return "camel_or_model"
    if upper_count >= 2 and any(c.islower() for c in tok):
        # Exclude plain Title-Case hyphenated words like "Low-Rank"
        parts = tok.split("-")
        if any(
            sum(1 for c in part if c.isupper()) >= 2
            or (len(part) >= 2 and any(c.isupper() for c in part[1:]))
            for part in parts
        ):
            return "camel_or_model"

    if has_hyphen:
        return "hyphenated"
    return "word"


def singularize_word(low: str) -> str:
    if low in IRREGULAR_PLURALS:
        return IRREGULAR_PLURALS[low]
    if low in SINGULAR_S_EXCEPTIONS or len(low) < 4:
        return low
    if low.endswith("ies") and len(low) >= 5 and low[-4] not in "aeiou":
        return low[:-3] + "y"
    if low.endswith(("sses", "xes", "ches", "shes")) and len(low) >= 5:
        return low[:-2]
    if (
        low.endswith("s")
        and not low.endswith(("ss", "us", "is", "os", "as", "ys", "ics", "sis", "ous", "ias", "nes"))
    ):
        return low[:-1]
    return low


def canonicalize_token(tok: str, kind: str) -> str:
    if kind == "acronym":
        if tok.endswith("s") and len(tok) >= 3 and tok[:-1].isupper():
            return tok[:-1].lower()
        return tok.lower()
    if kind == "camel_or_model":
        return tok.lower()
    if kind == "hyphenated":
        parts = tok.lower().split("-")
        parts[-1] = singularize_word(parts[-1])
        return "-".join(parts)
    return singularize_word(tok.lower())


def is_valid_token(tok: str, kind: str) -> bool:
    if len(tok) < 2 or len(tok) > 40:
        return False
    if kind == "other":
        return False
    # Reject bare variable-like letter+digits such as x1, a2, p0 unless known format
    if kind == "camel_or_model":
        if re.match(r"^[a-z]\d+$", tok):
            return False
        if re.match(r"^\d+[a-z]{1}$", tok) and tok.lower() not in ("1d", "2d", "3d", "4d"):
            return False
    return True


def _match_acronym_expansion(phrase: str, abbr: str) -> Optional[str]:
    """Trim leading words from `phrase` so its initials match `abbr`, or return None."""
    abbr_clean = abbr[:-1] if (abbr.endswith("s") and len(abbr) >= 3 and abbr[:-1].isupper()) else abbr
    abbr_letters = [c.lower() for c in abbr_clean if c.isalpha()]
    if len(abbr_letters) < 2 or len(abbr_letters) > 8:
        return None

    raw_words = phrase.split()
    if len(raw_words) < 2:
        return None

    # Expand hyphenated words into sub-initials for matching while keeping original word index
    word_initials: List[List[str]] = []
    for w in raw_words:
        sub = [p[0].lower() for p in w.split("-") if p and p[0].isalpha()]
        word_initials.append(sub)

    first_letter = abbr_letters[0]
    for start in range(len(raw_words)):
        if not word_initials[start] or word_initials[start][0] != first_letter:
            continue
        cand_words = raw_words[start:]
        # First word cannot be a bare stopword
        if cand_words[0].lower() in GENERAL_STOPWORDS:
            continue
        # Flatten initials across candidate words, allowing connectors to be skipped
        # and hyphen sub-parts or internal letters (e.g. LoRA = Low-Rank Adaptation)
        ai = 0
        matched_words = 0
        ok = True
        for wi, w in enumerate(cand_words):
            low = w.lower()
            if ai >= len(abbr_letters):
                ok = False
                break
            sub_inits = word_initials[start + wi]
            if not sub_inits:
                continue
            if low in ACRONYM_CONNECTOR_WORDS and sub_inits[0] != abbr_letters[ai]:
                continue
            # Try matching one or more consecutive abbr letters inside this word
            advanced = 0
            # First try sub-initials (e.g. Low-Rank -> l, r)
            pos = 0
            for ch in sub_inits:
                if ai + advanced < len(abbr_letters) and ch == abbr_letters[ai + advanced]:
                    advanced += 1
                    pos += 1
            # Allow 2-letter prefix match (e.g., Lo in Low-Rank)
            if advanced == 1 and ai + 1 < len(abbr_letters) and len(low) >= 2 and low[1] == abbr_letters[ai + 1]:
                # Only consume 2nd letter if remaining words aren't enough otherwise
                rem_words = len(cand_words) - wi - 1
                rem_abbr = len(abbr_letters) - (ai + 1)
                if rem_abbr > rem_words:
                    advanced += 1
            if advanced == 0:
                ok = False
                break
            ai += advanced
            matched_words += 1

        if ok and ai == len(abbr_letters) and matched_words >= 2:
            expansion = " ".join(cand_words).strip("- ")
            if len(expansion) >= len(abbr_clean) + 3:
                return expansion
    return None


def extract_terms_from_segments(
    segments: Sequence[Tuple[str, str, str]],
    stopwords: Set[str],
    max_ngram: int,
) -> Tuple[int, Dict[str, Tuple[str, int, int, Dict[str, int]]], Dict[Tuple[str, str], Tuple[int, str]]]:
    """Extract per-paper unigrams, N-grams, and acronym pairs from prose segments."""
    # canonical -> [kind, tf, abstract_hits, surface_counts]
    terms: Dict[str, List[object]] = {}
    acronyms: Dict[Tuple[str, str], List[object]] = {}
    total_tokens = 0

    def _add_term(canon: str, kind: str, surface: str, is_abs: bool) -> None:
        entry = terms.get(canon)
        if entry is None:
            terms[canon] = [kind, 1, 1 if is_abs else 0, {surface: 1}]
        else:
            # Prefer more specific kind if seen across contexts
            if entry[0] == "word" and kind != "word":
                entry[0] = kind
            entry[1] = int(entry[1]) + 1
            if is_abs:
                entry[2] = int(entry[2]) + 1
            sc: Dict[str, int] = entry[3]  # type: ignore[assignment]
            if surface in sc:
                sc[surface] += 1
            elif len(sc) < 6:
                sc[surface] = 1

    for _file, env, text in segments:
        is_abs = env in ("abstract", "title")

        # 1. Acronym-Expansion pairs before splitting parentheses
        for m in RE_ACRONYM_PAIR.finditer(text):
            raw_phrase = m.group(1)
            raw_abbr = m.group(2)
            expansion = _match_acronym_expansion(raw_phrase, raw_abbr)
            if expansion:
                abbr_key = raw_abbr[:-1] if (raw_abbr.endswith("s") and raw_abbr[:-1].isupper()) else raw_abbr
                exp_canon = " ".join(
                    canonicalize_token(t, classify_token(t)) for t in RE_TOKEN.findall(expansion)
                )
                if exp_canon:
                    key = (abbr_key, exp_canon)
                    ae = acronyms.get(key)
                    if ae is None:
                        acronyms[key] = [1, expansion]
                    else:
                        ae[0] = int(ae[0]) + 1

        # 2. Chunk by sentence/clause punctuation and <MATH> so N-grams never cross boundaries
        for chunk in RE_CHUNK_SPLIT.split(text):
            if not chunk.strip():
                continue
            raw_toks = RE_TOKEN.findall(chunk)
            if not raw_toks:
                continue

            parsed: List[Tuple[str, str, str, bool]] = []  # (surface, canon, kind, is_stop)
            for tok in raw_toks:
                kind = classify_token(tok)
                if not is_valid_token(tok, kind):
                    parsed.append(("", "", "other", True))
                    continue
                canon = canonicalize_token(tok, kind)
                total_tokens += 1
                is_stop = (canon in stopwords) and (
                    kind != "camel_or_model"
                    and not (kind == "acronym" and len(canon) <= 3 and canon not in ("and", "for", "the", "are", "not", "all", "can", "has", "was", "one", "two", "its", "our", "use", "may", "but", "how", "who", "why", "too", "yet", "via", "per", "set", "new", "low", "key", "end", "out", "off", "any", "few", "own", "see", "let", "put", "get", "now", "non", "pre", "sub"))
                )
                parsed.append((tok, canon, kind, is_stop))
                if not is_stop:
                    _add_term(canon, kind, tok, is_abs)

            # 3. Contiguous N-grams (2..max_ngram) inside the chunk
            if max_ngram >= 2 and len(parsed) >= 2:
                plen = len(parsed)
                for i in range(plen):
                    s_surf, s_can, _s_kind, s_stop = parsed[i]
                    if not s_can or s_stop:
                        continue
                    max_l = min(max_ngram, plen - i)
                    for length in range(2, max_l + 1):
                        window = parsed[i : i + length]
                        # No invalid/broken token inside the N-gram
                        if any(not w[1] for w in window):
                            break
                        # Last token cannot be a stopword
                        if window[-1][3]:
                            continue
                        # Internal tokens may include at most 1 short connector (of/in/for/to/on/from)
                        inner_stops = [w[1] for w in window[1:-1] if w[3]]
                        if len(inner_stops) > 1 or any(sw not in ACRONYM_CONNECTOR_WORDS for sw in inner_stops):
                            continue
                        # Avoid phrases where all tokens are identical
                        if len({w[1] for w in window}) == 1:
                            continue
                        phrase_canon = " ".join(w[1] for w in window)
                        phrase_surf = " ".join(w[0] for w in window)
                        _add_term(phrase_canon, "phrase", phrase_surf, is_abs)

    final_terms: Dict[str, Tuple[str, int, int, Dict[str, int]]] = {
        k: (str(v[0]), int(v[1]), int(v[2]), v[3])  # type: ignore[arg-type]
        for k, v in terms.items()
    }
    final_acronyms: Dict[Tuple[str, str], Tuple[int, str]] = {
        k: (int(v[0]), str(v[1])) for k, v in acronyms.items()
    }
    return total_tokens, final_terms, final_acronyms


# ---------------------------------------------------------------------------
# Worker Function (Runs in ProcessPool)
# ---------------------------------------------------------------------------


class _WorkerHardTimeout(Exception):
    pass


def _worker_alarm_handler(_signum: int, _frame: object) -> None:
    raise _WorkerHardTimeout()


def process_one_paper(args: Tuple[int, str, str, str, str, float, int, bool, Tuple[str, ...]]) -> PaperWorkResult:
    (
        paper_idx,
        base_id,
        src_dir_str,
        mode,
        pdflatex_bin,
        compile_timeout,
        max_ngram,
        keep_academic_stopwords,
        extra_stopwords,
    ) = args

    t0 = time.monotonic()
    hard_limit = max(20, int(compile_timeout) + 15)
    has_alarm = hasattr(signal, "SIGALRM")
    prev_handler = None
    if has_alarm:
        prev_handler = signal.signal(signal.SIGALRM, _worker_alarm_handler)
        signal.alarm(hard_limit)
    try:
        return _process_one_paper_inner(
            paper_idx,
            base_id,
            src_dir_str,
            mode,
            pdflatex_bin,
            compile_timeout,
            max_ngram,
            keep_academic_stopwords,
            extra_stopwords,
            t0,
        )
    except _WorkerHardTimeout:
        return PaperWorkResult(
            paper_idx=paper_idx,
            base_id=base_id,
            status="failed",
            mode=mode,
            tex_count=0,
            seg_count=0,
            token_count=0,
            elapsed_ms=int((time.monotonic() - t0) * 1000),
            error=f"worker_hard_timeout>{hard_limit}s",
            terms={},
            acronyms={},
        )
    except Exception as exc:
        return PaperWorkResult(
            paper_idx=paper_idx,
            base_id=base_id,
            status="failed",
            mode=mode,
            tex_count=0,
            seg_count=0,
            token_count=0,
            elapsed_ms=int((time.monotonic() - t0) * 1000),
            error=f"worker_err:{type(exc).__name__}:{exc}",
            terms={},
            acronyms={},
        )
    finally:
        if has_alarm:
            signal.alarm(0)
            if prev_handler is not None:
                signal.signal(signal.SIGALRM, prev_handler)


def _process_one_paper_inner(
    paper_idx: int,
    base_id: str,
    src_dir_str: str,
    mode: str,
    pdflatex_bin: str,
    compile_timeout: float,
    max_ngram: int,
    keep_academic_stopwords: bool,
    extra_stopwords: Tuple[str, ...],
    t0: float,
) -> PaperWorkResult:
    src_dir = Path(src_dir_str)
    tex_files = list_src_tex_files(src_dir)
    if not tex_files:
        return PaperWorkResult(
            paper_idx=paper_idx,
            base_id=base_id,
            status="empty",
            mode=mode,
            tex_count=0,
            seg_count=0,
            token_count=0,
            elapsed_ms=int((time.monotonic() - t0) * 1000),
            error="no_tex_files",
            terms={},
            acronyms={},
        )

    stopwords = set(GENERAL_STOPWORDS)
    if not keep_academic_stopwords:
        stopwords.update(ACADEMIC_STOPWORDS)
    if extra_stopwords:
        stopwords.update(extra_stopwords)

    segments: List[Tuple[str, str, str]] = []
    used_mode = mode
    err_note = ""

    main_tex, declared_compiler = detect_main_tex(src_dir, tex_files, base_id)
    can_try_engine = (
        mode in ("engine", "hybrid")
        and main_tex is not None
        and declared_compiler not in ("xelatex", "lualatex")
    )
    if can_try_engine and main_tex is not None:
        try:
            head = main_tex.read_text(encoding="utf-8", errors="replace")[:8192]
            if RE_NON_PDFLATEX_HINT.search(head):
                can_try_engine = False
                err_note = "non_pdflatex_pkg"
        except OSError:
            can_try_engine = False

    if can_try_engine and main_tex is not None:
        eng_segs, eng_err = extract_segments_engine(src_dir, main_tex, pdflatex_bin, compile_timeout)
        eng_word_est = sum(len(s[2].split()) for s in eng_segs)
        if eng_word_est >= 40 or (mode == "engine" and eng_segs):
            segments = eng_segs
            used_mode = "engine"
            if eng_err:
                err_note = f"engine_warn:{eng_err}"
        elif mode == "engine":
            return PaperWorkResult(
                paper_idx=paper_idx,
                base_id=base_id,
                status="failed",
                mode="engine",
                tex_count=len(tex_files),
                seg_count=0,
                token_count=0,
                elapsed_ms=int((time.monotonic() - t0) * 1000),
                error=eng_err or f"sparse_output({eng_word_est}w)",
                terms={},
                acronyms={},
            )
        else:
            # Hybrid fallback to static
            segments = extract_segments_static(src_dir, tex_files)
            used_mode = "static_fallback"
            err_note = eng_err or f"sparse_engine({eng_word_est}w)"
    else:
        if mode == "engine":
            return PaperWorkResult(
                paper_idx=paper_idx,
                base_id=base_id,
                status="failed",
                mode="engine",
                tex_count=len(tex_files),
                seg_count=0,
                token_count=0,
                elapsed_ms=int((time.monotonic() - t0) * 1000),
                error=err_note or "no_main_tex",
                terms={},
                acronyms={},
            )
        segments = extract_segments_static(src_dir, tex_files)
        used_mode = "static" if mode == "static" else "static_fallback"

    token_count, terms, acronyms = extract_terms_from_segments(segments, stopwords, max_ngram)
    elapsed_ms = int((time.monotonic() - t0) * 1000)
    return PaperWorkResult(
        paper_idx=paper_idx,
        base_id=base_id,
        status="done",
        mode=used_mode,
        tex_count=len(tex_files),
        seg_count=len(segments),
        token_count=token_count,
        elapsed_ms=elapsed_ms,
        error=err_note,
        terms=terms,
        acronyms=acronyms,
    )


# ---------------------------------------------------------------------------
# Constant-Memory Sharded Spill + External K-Way Merge
# ---------------------------------------------------------------------------


def merge_surface_counts(dst: Dict[str, int], src: Dict[str, int], cap: int = 5) -> None:
    for k, v in src.items():
        dst[k] = dst.get(k, 0) + v
    if len(dst) > cap * 2:
        top = sorted(dst.items(), key=lambda kv: (-kv[1], kv[0]))[:cap]
        dst.clear()
        dst.update(top)


def merge_sample_ids(dst: List[int], src: Iterable[int], cap: int = 3) -> None:
    for pid in src:
        if len(dst) >= cap:
            return
        if pid not in dst:
            dst.append(pid)


class ShardAccumulator:
    """In-memory batch aggregator that spills sorted gzipped TSV shards to disk."""

    def __init__(self, shards_dir: Path, max_keys_per_shard: int = 400_000, max_sample_papers: int = 3):
        self.shards_dir = shards_dir
        self.shards_dir.mkdir(parents=True, exist_ok=True)
        self.max_keys = max_keys_per_shard
        self.max_sample_papers = max_sample_papers

        # Find next shard index so --resume appends cleanly without overwriting
        existing = sorted(self.shards_dir.glob("terms_*.tsv.gz"))
        self.shard_seq = len(existing) + 1

        # key -> [kind, tf, df, abs_hits, surface_dict, sample_paper_ids]
        self.term_buf: Dict[str, List[object]] = {}
        # (abbr, exp_canon) -> [tf, df, best_exp_dict, sample_paper_ids]
        self.acro_buf: Dict[Tuple[str, str], List[object]] = {}

    def add_paper_result(self, res: PaperWorkResult) -> bool:
        """Add one paper's counts; returns True when term_buf reached spill threshold."""
        pid = res.paper_idx
        for canon, (kind, tf, abs_hits, surf_map) in res.terms.items():
            entry = self.term_buf.get(canon)
            if entry is None:
                top_surf = dict(sorted(surf_map.items(), key=lambda kv: (-kv[1], kv[0]))[:5])
                self.term_buf[canon] = [kind, tf, 1, abs_hits, top_surf, [pid]]
            else:
                if entry[0] == "word" and kind != "word":
                    entry[0] = kind
                entry[1] = int(entry[1]) + tf
                entry[2] = int(entry[2]) + 1
                entry[3] = int(entry[3]) + abs_hits
                merge_surface_counts(entry[4], surf_map, cap=5)  # type: ignore[arg-type]
                sids: List[int] = entry[5]  # type: ignore[assignment]
                if len(sids) < self.max_sample_papers:
                    sids.append(pid)

        for key, (tf, exp_surf) in res.acronyms.items():
            ae = self.acro_buf.get(key)
            if ae is None:
                self.acro_buf[key] = [tf, 1, {exp_surf: tf}, [pid]]
            else:
                ae[0] = int(ae[0]) + tf
                ae[1] = int(ae[1]) + 1
                merge_surface_counts(ae[2], {exp_surf: tf}, cap=4)  # type: ignore[arg-type]
                sids = ae[3]  # type: ignore[assignment]
                if len(sids) < self.max_sample_papers:
                    sids.append(pid)

        return len(self.term_buf) >= self.max_keys

    def flush_shard(self) -> None:
        if not self.term_buf and not self.acro_buf:
            return
        idx = self.shard_seq
        self.shard_seq += 1

        if self.term_buf:
            t_path = self.shards_dir / f"terms_{idx:06d}.tsv.gz"
            with gzip.open(t_path, "wt", encoding="utf-8", compresslevel=3) as fh:
                for canon in sorted(self.term_buf.keys()):
                    kind, tf, df, abs_hits, surf_map, sids = self.term_buf[canon]
                    top_surf = dict(sorted(surf_map.items(), key=lambda kv: (-kv[1], kv[0]))[:5])  # type: ignore[attr-defined]
                    sids_str = ",".join(str(x) for x in sids)  # type: ignore[union-attr]
                    fh.write(
                        f"{canon}\t{kind}\t{tf}\t{df}\t{abs_hits}\t"
                        f"{json.dumps(top_surf, ensure_ascii=False)}\t{sids_str}\n"
                    )
            self.term_buf.clear()

        if self.acro_buf:
            a_path = self.shards_dir / f"acronyms_{idx:06d}.tsv.gz"
            with gzip.open(a_path, "wt", encoding="utf-8", compresslevel=3) as fh:
                for abbr, exp_canon in sorted(self.acro_buf.keys()):
                    tf, df, exp_map, sids = self.acro_buf[(abbr, exp_canon)]
                    top_exp = dict(sorted(exp_map.items(), key=lambda kv: (-kv[1], kv[0]))[:4])  # type: ignore[attr-defined]
                    sids_str = ",".join(str(x) for x in sids)  # type: ignore[union-attr]
                    fh.write(
                        f"{abbr}\t{exp_canon}\t{tf}\t{df}\t"
                        f"{json.dumps(top_exp, ensure_ascii=False)}\t{sids_str}\n"
                    )
            self.acro_buf.clear()


def _iter_term_shard(path: Path) -> Iterator[Tuple[str, str, int, int, int, Dict[str, int], List[int]]]:
    with gzip.open(path, "rt", encoding="utf-8") as fh:
        for line in fh:
            parts = line.rstrip("\n").split("\t")
            if len(parts) < 7:
                continue
            canon, kind, tf_s, df_s, abs_s, surf_s, sids_s = parts[:7]
            sids = [int(x) for x in sids_s.split(",") if x]
            yield canon, kind, int(tf_s), int(df_s), int(abs_s), json.loads(surf_s), sids


def _iter_acro_shard(path: Path) -> Iterator[Tuple[str, str, int, int, Dict[str, int], List[int]]]:
    with gzip.open(path, "rt", encoding="utf-8") as fh:
        for line in fh:
            parts = line.rstrip("\n").split("\t")
            if len(parts) < 6:
                continue
            abbr, exp_canon, tf_s, df_s, exp_s, sids_s = parts[:6]
            sids = [int(x) for x in sids_s.split(",") if x]
            yield abbr, exp_canon, int(tf_s), int(df_s), json.loads(exp_s), sids


def merge_acronym_shards(
    shards_dir: Path,
    min_tf: int,
    min_df: int,
) -> List[Dict[str, object]]:
    paths = sorted(shards_dir.glob("acronyms_*.tsv.gz"))
    if not paths:
        return []
    iters = [_iter_acro_shard(p) for p in paths]
    merged: List[Dict[str, object]] = []

    cur_key: Optional[Tuple[str, str]] = None
    cur_tf = 0
    cur_df = 0
    cur_exp: Dict[str, int] = {}
    cur_sids: List[int] = []

    def _emit() -> None:
        if cur_key is None:
            return
        if cur_tf >= max(1, min_tf // 2) and cur_df >= min_df:
            best_exp = max(cur_exp.items(), key=lambda kv: (kv[1], kv[0]))[0]
            merged.append({
                "abbr": cur_key[0],
                "expansion": best_exp,
                "expansion_canonical": cur_key[1],
                "tf": cur_tf,
                "df": cur_df,
                "sample_paper_ids": list(cur_sids),
            })

    for abbr, exp_canon, tf, df, exp_map, sids in heapq.merge(*iters, key=lambda r: (r[0], r[1])):
        key = (abbr, exp_canon)
        if key != cur_key:
            _emit()
            cur_key = key
            cur_tf = tf
            cur_df = df
            cur_exp = dict(exp_map)
            cur_sids = list(sids[:3])
        else:
            cur_tf += tf
            cur_df += df
            merge_surface_counts(cur_exp, exp_map, cap=4)
            merge_sample_ids(cur_sids, sids, cap=3)
    _emit()

    merged.sort(key=lambda r: (-int(r["df"]), -int(r["tf"]), str(r["abbr"])))  # type: ignore[arg-type]
    return merged


def merge_and_score_terms(
    shards_dir: Path,
    total_docs: int,
    min_tf: int,
    min_df: int,
    top_k: int,
    author_surnames: Dict[str, int],
    acronym_expansions: Set[str],
    acronym_abbrs: Set[str],
    candidate_pool_cap: int = 200_000,
) -> List[Dict[str, object]]:
    """K-way external merge over term shards, C-Value phrase scoring, and final Top-K ranking."""
    paths = sorted(shards_dir.glob("terms_*.tsv.gz"))
    if not paths:
        return []
    iters = [_iter_term_shard(p) for p in paths]

    # Maintain a bounded min-heap of surviving candidates so memory stays strictly bounded
    # even on 500k+ paper archives.
    pool_heap: List[Tuple[float, str, Dict[str, object]]] = []

    cur_canon: Optional[str] = None
    cur_kind = "word"
    cur_tf = 0
    cur_df = 0
    cur_abs = 0
    cur_surf: Dict[str, int] = {}
    cur_sids: List[int] = []

    def _emit() -> None:
        if cur_canon is None:
            return
        if cur_tf < min_tf or cur_df < min_df:
            return
        pre_score = cur_tf * math.log1p(cur_df)
        sorted_surf = sorted(cur_surf.items(), key=lambda kv: (-kv[1], kv[0]))
        best_surface = sorted_surf[0][0] if sorted_surf else cur_canon
        variants = [s for s, _ in sorted_surf[:5]]
        total_surf_cnt = max(1, sum(cnt for _, cnt in sorted_surf))
        cap_ratio = sum(cnt for s, cnt in sorted_surf if s and s[0].isupper()) / total_surf_cnt
        # Determine effective kind from dominant surface forms so occasional ALL-CAPS headings
        # (e.g. "MODEL", "TRAINING") never misclassify ordinary words as acronyms.
        eff_kind = cur_kind
        if eff_kind != "phrase":
            eff_kind = classify_token(best_surface)
            if eff_kind == "acronym":
                acro_ratio = sum(
                    cnt for s, cnt in sorted_surf if classify_token(s) == "acronym"
                ) / total_surf_cnt
                if acro_ratio < 0.60:
                    eff_kind = "word"
        rec: Dict[str, object] = {
            "term": best_surface,
            "canonical": cur_canon,
            "kind": eff_kind,
            "tf": cur_tf,
            "df": cur_df,
            "abstract_hits": cur_abs,
            "variants": variants,
            "cap_ratio": cap_ratio,
            "sample_paper_ids": list(cur_sids),
        }
        item = (pre_score, cur_canon, rec)
        if len(pool_heap) < candidate_pool_cap:
            heapq.heappush(pool_heap, item)
        elif pre_score > pool_heap[0][0]:
            heapq.heapreplace(pool_heap, item)

    for canon, kind, tf, df, abs_hits, surf_map, sids in heapq.merge(*iters, key=lambda r: r[0]):
        if canon != cur_canon:
            _emit()
            cur_canon = canon
            cur_kind = kind
            cur_tf = tf
            cur_df = df
            cur_abs = abs_hits
            cur_surf = dict(surf_map)
            cur_sids = list(sids[:3])
        else:
            if cur_kind == "word" and kind != "word":
                cur_kind = kind
            cur_tf += tf
            cur_df += df
            cur_abs += abs_hits
            merge_surface_counts(cur_surf, surf_map, cap=5)
            merge_sample_ids(cur_sids, sids, cap=3)
    _emit()

    candidates: Dict[str, Dict[str, object]] = {rec["canonical"]: rec for _, _, rec in pool_heap}  # type: ignore[misc]

    # C-Value computation to suppress nested sub-phrase fragments (e.g. "large language" inside "large language model")
    nested_tf_sum: Dict[str, int] = collections.defaultdict(int)
    nested_cnt: Dict[str, int] = collections.defaultdict(int)

    phrases_by_len: List[Tuple[int, str, int]] = []
    for canon, rec in candidates.items():
        if rec["kind"] == "phrase":
            wlen = len(canon.split())
            if wlen >= 2:
                phrases_by_len.append((wlen, canon, int(rec["tf"])))  # type: ignore[arg-type]

    # Process longest phrases first
    phrases_by_len.sort(key=lambda x: -x[0])
    for wlen, canon, tf in phrases_by_len:
        words = canon.split()
        for sub_len in range(2, wlen):
            for start in range(0, wlen - sub_len + 1):
                sub = " ".join(words[start : start + sub_len])
                if sub in candidates:
                    nested_tf_sum[sub] += tf
                    nested_cnt[sub] += 1

    # Compute final composite glossary score
    ranked: List[Dict[str, object]] = []
    docs_denom = max(1, total_docs)

    for canon, rec in candidates.items():
        kind = str(rec["kind"])
        tf = int(rec["tf"])  # type: ignore[arg-type]
        df = int(rec["df"])  # type: ignore[arg-type]
        abs_hits = int(rec["abstract_hits"])  # type: ignore[arg-type]
        cap_ratio = float(rec.pop("cap_ratio", 0.0))  # type: ignore[arg-type]
        doc_ratio = df / docs_denom

        if kind == "phrase":
            wlen = len(canon.split())
            if nested_cnt[canon] > 0:
                eff_tf = max(0.0, tf - (nested_tf_sum[canon] / nested_cnt[canon]))
            else:
                eff_tf = float(tf)
            c_value = math.log2(wlen + 1) * eff_tf
        else:
            c_value = float(tf)

        # Skip phrases completely subsumed by longer phrases
        if kind == "phrase" and c_value < max(1.0, min_tf * 0.35):
            continue

        mult = 1.0
        if kind in ("acronym", "camel_or_model", "hyphenated"):
            mult *= 1.35
        if canon in acronym_expansions or canon in acronym_abbrs:
            mult *= 1.50
        if abs_hits > 0:
            mult *= 1.0 + min(0.25, 0.08 * math.log1p(abs_hits))

        # Penalize overly ubiquitous generic words when scanning multi-paper archives
        if total_docs >= 20 and doc_ratio > 0.65 and kind == "word":
            mult *= max(0.35, 1.0 - (doc_ratio - 0.65))

        # Weak author-surname tagging (only for predominantly capitalized unigrams)
        possible_author = (
            kind == "word"
            and canon in author_surnames
            and author_surnames[canon] >= 2
            and cap_ratio >= 0.80
            and canon not in acronym_expansions
            and canon not in SINGULAR_S_EXCEPTIONS
        )
        if possible_author:
            mult *= 0.35

        score = c_value * math.log1p(df) * mult
        rec["doc_ratio"] = round(doc_ratio, 4)
        rec["c_value"] = round(c_value, 2)
        rec["score"] = round(score, 2)
        rec["possible_author"] = possible_author
        ranked.append(rec)

    ranked.sort(key=lambda r: (-float(r["score"]), -int(r["df"]), -int(r["tf"]), str(r["canonical"])))  # type: ignore[arg-type]
    return ranked[:top_k]


# ---------------------------------------------------------------------------
# Pass 2: Bounded Context Backfill (Top-K Only)
# ---------------------------------------------------------------------------


def make_centered_snippet(text: str, start: int, end: int, max_chars: int) -> str:
    if len(text) <= max_chars:
        return text
    half = max(20, (max_chars - (end - start)) // 2)
    s = max(0, start - half)
    e = min(len(text), end + half)
    # Snap to nearest word boundary
    if s > 0:
        sp = text.find(" ", s)
        if sp != -1 and sp < start:
            s = sp + 1
    if e < len(text):
        sp = text.rfind(" ", end, e)
        if sp != -1 and sp > end:
            e = sp
    prefix = "…" if s > 0 else ""
    suffix = "…" if e < len(text) else ""
    snippet = f"{prefix}{text[s:e].strip()}{suffix}"
    if len(snippet) > max_chars + 2:
        snippet = snippet[: max_chars - 1].rstrip() + "…"
    return snippet


def backfill_contexts(
    top_terms: List[Dict[str, object]],
    paper_lookup: Dict[int, Tuple[str, str]],
    max_contexts: int,
    context_chars: int,
) -> None:
    """Pass-2 backfill: open only papers referenced by Top-K terms and grab bounded snippets."""
    if max_contexts <= 0 or not top_terms:
        for rec in top_terms:
            rec.pop("sample_paper_ids", None)
            rec["contexts"] = []
        return

    paper_to_term_indices: Dict[int, List[int]] = collections.defaultdict(list)
    compiled_patterns: List[re.Pattern[str]] = []

    for idx, rec in enumerate(top_terms):
        rec["contexts"] = []
        variants = rec.get("variants") or [rec["term"]]
        alts = sorted({re.escape(str(v)) for v in variants if v}, key=len, reverse=True)
        compiled_patterns.append(re.compile(r"\b(?:" + "|".join(alts) + r")\b", re.IGNORECASE))
        for pid in rec.get("sample_paper_ids") or []:  # type: ignore[union-attr]
            paper_to_term_indices[int(pid)].append(idx)

    for pid, term_indices in paper_to_term_indices.items():
        info = paper_lookup.get(pid)
        if not info:
            continue
        base_id, src_dir_str = info
        needed = [
            ti for ti in term_indices if len(top_terms[ti]["contexts"]) < max_contexts  # type: ignore[arg-type]
        ]
        if not needed:
            continue
        src_dir = Path(src_dir_str)
        if not src_dir.is_dir():
            continue
        tex_files = list_src_tex_files(src_dir)
        segments = extract_segments_static(src_dir, tex_files)
        # Prioritize abstract / title segments first for cleaner glossary contexts
        segments.sort(key=lambda s: 0 if s[1] in ("abstract", "title") else 1)

        matched_this_paper: Set[int] = set()
        for rel_file, _env, seg_text in segments:
            if len(matched_this_paper) == len(needed):
                break
            for ti in needed:
                if ti in matched_this_paper:
                    continue
                ctxs: List[Dict[str, str]] = top_terms[ti]["contexts"]  # type: ignore[assignment]
                if len(ctxs) >= max_contexts:
                    matched_this_paper.add(ti)
                    continue
                m = compiled_patterns[ti].search(seg_text)
                if m:
                    ctxs.append({
                        "paper": base_id,
                        "file": rel_file,
                        "text": make_centered_snippet(seg_text, m.start(), m.end(), context_chars),
                    })
                    matched_this_paper.add(ti)

    for rec in top_terms:
        rec.pop("sample_paper_ids", None)


# ---------------------------------------------------------------------------
# SQLite Checkpoint Store
# ---------------------------------------------------------------------------


def init_state_db(db_path: Path) -> sqlite3.Connection:
    conn = sqlite3.connect(str(db_path))
    conn.execute("PRAGMA journal_mode=WAL;")
    conn.execute("PRAGMA synchronous=NORMAL;")
    conn.execute(
        """
        CREATE TABLE IF NOT EXISTS papers (
            paper_idx   INTEGER PRIMARY KEY AUTOINCREMENT,
            base_id     TEXT UNIQUE NOT NULL,
            version     INTEGER NOT NULL,
            rel_path    TEXT NOT NULL,
            src_path    TEXT NOT NULL,
            status      TEXT NOT NULL DEFAULT 'pending',
            mode        TEXT NOT NULL DEFAULT '',
            tex_count   INTEGER NOT NULL DEFAULT 0,
            seg_count   INTEGER NOT NULL DEFAULT 0,
            token_count INTEGER NOT NULL DEFAULT 0,
            elapsed_ms  INTEGER NOT NULL DEFAULT 0,
            error       TEXT NOT NULL DEFAULT ''
        )
        """
    )
    conn.execute(
        """
        CREATE TABLE IF NOT EXISTS author_surnames (
            surname TEXT PRIMARY KEY,
            count   INTEGER NOT NULL
        )
        """
    )
    conn.commit()
    return conn


def sync_discovered_papers(
    conn: sqlite3.Connection,
    papers: Sequence[PaperEntry],
    resume: bool,
) -> Tuple[List[Tuple[int, str, str]], Dict[int, Tuple[str, str]]]:
    """Upsert discovered papers into SQLite and return pending work items + full lookup."""
    if not resume:
        conn.execute("DELETE FROM papers")
        conn.execute("DELETE FROM author_surnames")
        conn.commit()

    author_counter: collections.Counter[str] = collections.Counter()
    existing_ids: Set[str] = {
        row[0] for row in conn.execute("SELECT base_id FROM papers").fetchall()
    }

    new_rows = []
    for p in papers:
        if p.base_id not in existing_ids:
            new_rows.append((p.base_id, p.version, p.rel_path, str(p.src_dir)))
            for s in p.authors:
                author_counter[s] += 1

    if new_rows:
        conn.executemany(
            "INSERT OR IGNORE INTO papers(base_id, version, rel_path, src_path) VALUES (?, ?, ?, ?)",
            new_rows,
        )
    if author_counter:
        conn.executemany(
            """
            INSERT INTO author_surnames(surname, count) VALUES (?, ?)
            ON CONFLICT(surname) DO UPDATE SET count = count + excluded.count
            """,
            list(author_counter.items()),
        )
    conn.commit()

    pending = [
        (int(r[0]), str(r[1]), str(r[2]))
        for r in conn.execute(
            "SELECT paper_idx, base_id, src_path FROM papers WHERE status = 'pending' ORDER BY paper_idx"
        ).fetchall()
    ]
    lookup = {
        int(r[0]): (str(r[1]), str(r[2]))
        for r in conn.execute("SELECT paper_idx, base_id, src_path FROM papers").fetchall()
    }
    return pending, lookup


# ---------------------------------------------------------------------------
# Output Writers & CLI
# ---------------------------------------------------------------------------


def default_pdflatex_bin() -> str:
    repo_root = Path(__file__).resolve().parent.parent
    rel_bin = repo_root / "target" / "release" / "hjfy-pdflatex"
    if rel_bin.is_file():
        return str(rel_bin)
    dbg_bin = repo_root / "target" / "debug" / "hjfy-pdflatex"
    if dbg_bin.is_file():
        return str(dbg_bin)
    return shutil.which("hjfy-pdflatex") or "hjfy-pdflatex"


def load_extra_stopwords(path: Optional[str]) -> Tuple[str, ...]:
    if not path:
        return ()
    words: List[str] = []
    with open(path, "r", encoding="utf-8") as fh:
        for line in fh:
            w = line.strip().lower()
            if w and not w.startswith("#"):
                words.append(w)
    return tuple(words)


def write_outputs(
    out_dir: Path,
    terms: List[Dict[str, object]],
    acronyms: List[Dict[str, object]],
    report: Dict[str, object],
) -> None:
    # 1. glossary_terms.csv
    csv_path = out_dir / "glossary_terms.csv"
    with csv_path.open("w", encoding="utf-8", newline="") as fh:
        writer = csv.writer(fh)
        writer.writerow([
            "rank", "term", "canonical", "kind", "tf", "df", "doc_ratio",
            "c_value", "score", "possible_author", "variants", "sample_context",
        ])
        for rank, rec in enumerate(terms, 1):
            ctxs = rec.get("contexts") or []
            first_ctx = f"[{ctxs[0]['paper']}] {ctxs[0]['text']}" if ctxs else ""  # type: ignore[index]
            writer.writerow([
                rank,
                rec["term"],
                rec["canonical"],
                rec["kind"],
                rec["tf"],
                rec["df"],
                rec["doc_ratio"],
                rec["c_value"],
                rec["score"],
                rec["possible_author"],
                " | ".join(str(v) for v in (rec.get("variants") or [])),  # type: ignore[union-attr]
                first_ctx,
            ])

    # 2. glossary_terms.json
    json_path = out_dir / "glossary_terms.json"
    with json_path.open("w", encoding="utf-8") as fh:
        json.dump(
            {
                "summary": report,
                "acronyms_top": [
                    {k: v for k, v in a.items() if k != "sample_paper_ids"}
                    for a in acronyms[:1000]
                ],
                "terms": terms,
            },
            fh,
            ensure_ascii=False,
            indent=2,
        )

    # 3. acronyms.csv
    acro_csv = out_dir / "acronyms.csv"
    with acro_csv.open("w", encoding="utf-8", newline="") as fh:
        writer = csv.writer(fh)
        writer.writerow(["abbr", "expansion", "tf", "df"])
        for a in acronyms:
            writer.writerow([a["abbr"], a["expansion"], a["tf"], a["df"]])

    # 4. run_report.json
    rep_path = out_dir / "run_report.json"
    with rep_path.open("w", encoding="utf-8") as fh:
        json.dump(report, fh, ensure_ascii=False, indent=2)


def build_arg_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(
        description="Extract English word/phrase frequencies & glossary candidates from large arXiv LaTeX archives."
    )
    p.add_argument("root", help="Root archive directory (e.g. /path/to/arxiv/archive)")
    p.add_argument("--out-dir", required=True, help="Output directory for state DB, shards, and CSV/JSON reports")
    p.add_argument(
        "--mode",
        choices=("hybrid", "engine", "static"),
        default="hybrid",
        help="Extraction backend: hybrid (engine first + static fallback), engine only, or static only",
    )
    p.add_argument(
        "--pdflatex",
        default=default_pdflatex_bin(),
        help="Path to hjfy-pdflatex binary (default: auto-detected from target/release or PATH)",
    )
    p.add_argument("--workers", type=int, default=max(1, (os.cpu_count() or 4) // 2), help="Worker processes")
    p.add_argument("--compile-timeout", type=float, default=8.0, help="Per-paper hjfy-pdflatex timeout in seconds")
    p.add_argument("--max-depth", type=int, default=4, help="Max directory depth when locating paper `src/` folders")
    p.add_argument("--limit", type=int, default=0, help="Process at most N papers (0 = unlimited, useful for sampling)")
    p.add_argument("--resume", action="store_true", help="Resume from existing state.sqlite3 and shards in --out-dir")
    p.add_argument("--finalize-only", action="store_true", help="Skip scanning and re-merge existing shards with new filters")
    p.add_argument("--min-tf", type=int, default=3, help="Minimum total term frequency")
    p.add_argument("--min-df", type=int, default=1, help="Minimum document frequency (number of papers)")
    p.add_argument("--max-ngram", type=int, default=4, help="Maximum phrase length (1..4)")
    p.add_argument("--top", type=int, default=5000, help="Number of top glossary terms to export")
    p.add_argument("--max-contexts", type=int, default=2, help="Max context snippets per Top-K term (0 disables)")
    p.add_argument("--context-chars", type=int, default=160, help="Max characters per context snippet")
    p.add_argument("--shard-keys", type=int, default=400_000, help="Max unique keys in RAM before spilling a shard")
    p.add_argument("--keep-academic-stopwords", action="store_true", help="Do not filter generic academic scaffolding words")
    p.add_argument("--extra-stopwords", default=None, help="Optional file of extra stopwords (one per line)")
    return p


def main(argv: Optional[Sequence[str]] = None) -> int:
    args = build_arg_parser().parse_args(argv)
    t_start = time.monotonic()

    root = Path(args.root).resolve()
    out_dir = Path(args.out_dir).resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    shards_dir = out_dir / "shards"
    db_path = out_dir / "state.sqlite3"

    if not args.resume and not args.finalize_only and shards_dir.exists():
        shutil.rmtree(shards_dir)

    conn = init_state_db(db_path)

    if not args.finalize_only:
        print(f"[scan] Discovering paper src/ folders under {root} (max_depth={args.max_depth})...", file=sys.stderr)
        papers = discover_papers(root, max_depth=args.max_depth)
        if args.limit > 0:
            papers = papers[: args.limit]
        print(f"[scan] Discovered {len(papers)} deduplicated papers.", file=sys.stderr)

        pending, paper_lookup = sync_discovered_papers(conn, papers, resume=args.resume)
        print(
            f"[scan] Pending: {len(pending)} papers | Mode: {args.mode} | Workers: {args.workers}",
            file=sys.stderr,
        )

        extra_sw = load_extra_stopwords(args.extra_stopwords)
        acc = ShardAccumulator(
            shards_dir=shards_dir,
            max_keys_per_shard=args.shard_keys,
            max_sample_papers=max(3, args.max_contexts + 1) if args.max_contexts > 0 else 0,
        )

        work_items = [
            (
                pid,
                base_id,
                src_path,
                args.mode,
                args.pdflatex,
                args.compile_timeout,
                args.max_ngram,
                args.keep_academic_stopwords,
                extra_sw,
            )
            for pid, base_id, src_path in pending
        ]

        done_count = 0
        db_batch: List[Tuple[str, str, int, int, int, int, str, int]] = []

        def _checkpoint() -> None:
            # Flush shard first, then mark those exact papers done in SQLite so --resume
            # stays 100% consistent with persisted shards.
            acc.flush_shard()
            if db_batch:
                conn.executemany(
                    """
                    UPDATE papers
                    SET status=?, mode=?, tex_count=?, seg_count=?, token_count=?, elapsed_ms=?, error=?
                    WHERE paper_idx=?
                    """,
                    db_batch,
                )
                conn.commit()
                db_batch.clear()

        def _record_result(res: PaperWorkResult) -> None:
            nonlocal done_count
            done_count += 1
            should_spill = False
            if res.status == "done":
                should_spill = acc.add_paper_result(res)
            db_batch.append((
                res.status,
                res.mode,
                res.tex_count,
                res.seg_count,
                res.token_count,
                res.elapsed_ms,
                res.error,
                res.paper_idx,
            ))
            if should_spill or len(db_batch) >= 200:
                _checkpoint()
            if done_count % 50 == 0 or done_count == len(work_items):
                elapsed = time.monotonic() - t_start
                rate = done_count / max(0.01, elapsed)
                print(
                    f"[progress] {done_count}/{len(work_items)} papers "
                    f"({rate:.1f} papers/s, mode={res.mode}, last={res.base_id})",
                    file=sys.stderr,
                )

        if work_items:
            if args.workers <= 1:
                for item in work_items:
                    _record_result(process_one_paper(item))
            else:
                max_in_flight = max(args.workers * 4, 16)
                it = iter(work_items)
                in_flight: Set[concurrent.futures.Future[PaperWorkResult]] = set()
                with concurrent.futures.ProcessPoolExecutor(max_workers=args.workers) as pool:
                    for _ in range(min(max_in_flight, len(work_items))):
                        in_flight.add(pool.submit(process_one_paper, next(it)))
                    while in_flight:
                        done_futs, in_flight = concurrent.futures.wait(
                            in_flight, return_when=concurrent.futures.FIRST_COMPLETED
                        )
                        for fut in done_futs:
                            _record_result(fut.result())
                            try:
                                in_flight.add(pool.submit(process_one_paper, next(it)))
                            except StopIteration:
                                pass

        _checkpoint()
    else:
        paper_lookup = {
            int(r[0]): (str(r[1]), str(r[2]))
            for r in conn.execute("SELECT paper_idx, base_id, src_path FROM papers").fetchall()
        }

    # Gather stats & author surnames from SQLite
    mode_counts = dict(
        conn.execute("SELECT mode, COUNT(*) FROM papers WHERE status='done' GROUP BY mode").fetchall()
    )
    status_counts = dict(
        conn.execute("SELECT status, COUNT(*) FROM papers GROUP BY status").fetchall()
    )
    total_docs = int(status_counts.get("done", 0))
    total_tokens = int(
        conn.execute("SELECT COALESCE(SUM(token_count), 0) FROM papers WHERE status='done'").fetchone()[0]
    )
    author_surnames = {
        str(r[0]): int(r[1])
        for r in conn.execute("SELECT surname, count FROM author_surnames").fetchall()
    }

    print(
        f"[merge] Merging shards across {total_docs} completed papers ({total_tokens:,} tokens)...",
        file=sys.stderr,
    )
    acronyms = merge_acronym_shards(shards_dir, min_tf=args.min_tf, min_df=args.min_df)
    acro_exp_set = {str(a["expansion_canonical"]) for a in acronyms}
    acro_abbr_set = {str(a["abbr"]).lower() for a in acronyms}

    top_terms = merge_and_score_terms(
        shards_dir=shards_dir,
        total_docs=total_docs,
        min_tf=args.min_tf,
        min_df=args.min_df,
        top_k=args.top,
        author_surnames=author_surnames,
        acronym_expansions=acro_exp_set,
        acronym_abbrs=acro_abbr_set,
    )

    if args.max_contexts > 0 and top_terms:
        print(
            f"[context] Backfilling <= {args.max_contexts} bounded snippets (<= {args.context_chars} chars) "
            f"for top {len(top_terms)} terms...",
            file=sys.stderr,
        )
        backfill_contexts(top_terms, paper_lookup, args.max_contexts, args.context_chars)
    else:
        for rec in top_terms:
            rec.pop("sample_paper_ids", None)
            rec["contexts"] = []

    total_elapsed = round(time.monotonic() - t_start, 2)
    report = {
        "root": str(root),
        "mode_requested": args.mode,
        "papers_total": sum(int(v) for v in status_counts.values()),
        "papers_by_status": status_counts,
        "papers_done_by_mode": mode_counts,
        "total_tokens": total_tokens,
        "exported_terms": len(top_terms),
        "exported_acronyms": len(acronyms),
        "min_tf": args.min_tf,
        "min_df": args.min_df,
        "max_ngram": args.max_ngram,
        "max_contexts": args.max_contexts,
        "context_chars": args.context_chars,
        "elapsed_sec": total_elapsed,
    }

    write_outputs(out_dir, top_terms, acronyms, report)
    conn.close()

    print(
        f"[done] Exported {len(top_terms)} terms and {len(acronyms)} acronyms to {out_dir} in {total_elapsed}s.",
        file=sys.stderr,
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
