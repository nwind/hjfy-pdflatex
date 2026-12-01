#!/usr/bin/env bash
# Reproducible helper to fetch TeX Live 2026 source and build the baseline
# pdfTeX 1.40.29 static support libraries (`libpdftex.a`, `libkpathsea.a`,
# `libxpdf.a`, `libpng.a`, `libz.a`, `libmd5.a`, `lib/lib.a`) into `tmp/tl-build`.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
TL_TARBALL="texlive-20260301-source.tar.xz"
TL_DEFAULT_URL="https://mirrors.ctan.org/systems/texlive/Source/${TL_TARBALL}"
TL_FALLBACK_URL="https://ftp.math.utah.edu/pub/tex/historic/systems/texlive/2026/${TL_TARBALL}"

mkdir -p "${ROOT_DIR}/tmp"
if [[ ! -f "${ROOT_DIR}/tmp/${TL_TARBALL}" ]]; then
  if [[ -n "${TL_SOURCE_URL:-}" ]]; then
    echo "[sync-pdftex-src] Downloading ${TL_SOURCE_URL}..."
    curl -fSL --retry 3 --retry-delay 5 "${TL_SOURCE_URL}" -o "${ROOT_DIR}/tmp/${TL_TARBALL}"
  else
    echo "[sync-pdftex-src] Downloading ${TL_DEFAULT_URL}..."
    if ! curl -fSL --retry 3 --retry-delay 5 "${TL_DEFAULT_URL}" -o "${ROOT_DIR}/tmp/${TL_TARBALL}"; then
      echo "[sync-pdftex-src] Primary mirror failed, falling back to ${TL_FALLBACK_URL}..."
      curl -fSL --retry 3 --retry-delay 5 "${TL_FALLBACK_URL}" -o "${ROOT_DIR}/tmp/${TL_TARBALL}"
    fi
  fi
fi

if [[ ! -d "${ROOT_DIR}/tmp/texlive-20260301-source" ]]; then
  echo "[sync-pdftex-src] Extracting ${TL_TARBALL}..."
  # Exclude utils/asymptote/LspCpp which contains 3 dangling symlinks in upstream
  # TeX Live 2026 that cause MSYS2 tar on Windows to abort extraction.
  tar --exclude='*/utils/asymptote/LspCpp' -xf "${ROOT_DIR}/tmp/${TL_TARBALL}" -C "${ROOT_DIR}/tmp"
fi

IS_WINDOWS=0
case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*) IS_WINDOWS=1 ;;
esac

if [[ "${IS_WINDOWS}" -eq 1 ]]; then
  # Native Win32 kpathsea splits WEBINPUTS on ';' rather than ':'.
  # Rewrite web2c's hardcoded '.:$(srcdir)...' rules before configure runs.
  sed -i \
    -e "s|WEBINPUTS=\\.:\$(srcdir)/pdftexdir|WEBINPUTS='.;\$(srcdir)/pdftexdir'|g" \
    -e "s|WEBINPUTS=\\.:\$(srcdir)|WEBINPUTS='.;\$(srcdir)'|g" \
    "${ROOT_DIR}/tmp/texlive-20260301-source/texk/web2c/Makefile.in"
fi

rm -rf "${ROOT_DIR}/tmp/tl-build"
mkdir -p "${ROOT_DIR}/tmp/tl-build"
cd "${ROOT_DIR}/tmp/tl-build"

# GCC 15+ defaults to C23 where bool/true/false are keywords, breaking
# TeX Live's bundled MinGW pdftexdir/regex/regex_internal.h.
export CFLAGS="${CFLAGS:--g -O2} -std=gnu17"

../texlive-20260301-source/configure \
  --disable-all-pkgs \
  --enable-web2c \
  --enable-pdftex \
  --disable-tex --disable-etex --disable-xetex \
  --disable-luatex --disable-luahbtex --disable-luajittex --disable-luajithbtex \
  --disable-ptex --disable-eptex --disable-uptex --disable-euptex \
  --disable-aleph --disable-hitex --disable-texprof \
  --disable-mp --disable-pmp --disable-upmp \
  --disable-mf --disable-mf-nowin --disable-mflua --disable-mfluajit \
  --disable-web-progs --disable-synctex \
  --disable-shared --without-x --disable-native-texlive-build \
  --prefix="${ROOT_DIR}/tmp/tl-install"

JOBS="$(sysctl -n hw.ncpu 2>/dev/null || nproc 2>/dev/null || echo 4)"
if [[ "${IS_WINDOWS}" -eq 1 ]]; then
  # Pass V=1 so web2c bypasses silent-sh's `eval "$@"` (which would unquote ';').
  make -j"${JOBS}" V=1
else
  make -j"${JOBS}"
fi

echo "[sync-pdftex-src] Done. Built baseline:"
./texk/web2c/pdftex --version | head -n 3
