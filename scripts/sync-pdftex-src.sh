#!/usr/bin/env bash
# Reproducible helper to fetch TeX Live 2026 source and build the baseline
# pdfTeX 1.40.29 static support libraries (`libpdftex.a`, `libkpathsea.a`,
# `libxpdf.a`, `libpng.a`, `libz.a`, `libmd5.a`, `lib/lib.a`) into `tmp/tl-build`.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
TL_TARBALL="texlive-20260301-source.tar.xz"
TL_URL="${TL_SOURCE_URL:-https://mirrors.tuna.tsinghua.edu.cn/CTAN/systems/texlive/Source/${TL_TARBALL}}"

mkdir -p "${ROOT_DIR}/tmp"
if [[ ! -f "${ROOT_DIR}/tmp/${TL_TARBALL}" ]]; then
  echo "[sync-pdftex-src] Downloading ${TL_URL}..."
  curl -fSL "${TL_URL}" -o "${ROOT_DIR}/tmp/${TL_TARBALL}"
fi

if [[ ! -d "${ROOT_DIR}/tmp/texlive-20260301-source" ]]; then
  echo "[sync-pdftex-src] Extracting ${TL_TARBALL}..."
  tar -xf "${ROOT_DIR}/tmp/${TL_TARBALL}" -C "${ROOT_DIR}/tmp"
fi

rm -rf "${ROOT_DIR}/tmp/tl-build"
mkdir -p "${ROOT_DIR}/tmp/tl-build"
cd "${ROOT_DIR}/tmp/tl-build"

../texlive-20260301-source/configure \
  --disable-all-pkgs \
  --enable-web2c \
  --enable-pdftex \
  --disable-tex --disable-etex --disable-xetex \
  --disable-luatex --disable-luahbtex --disable-luajittex --disable-luajithbtex \
  --disable-ptex --disable-eptex --disable-uptex --disable-euptex \
  --disable-aleph --disable-hitex \
  --disable-mp --disable-pmp --disable-upmp \
  --disable-mf --disable-mf-nowin --disable-mflua --disable-mfluajit \
  --disable-web-progs --disable-synctex \
  --disable-shared --without-x --disable-native-texlive-build \
  --prefix="${ROOT_DIR}/tmp/tl-install"

JOBS="$(sysctl -n hw.ncpu 2>/dev/null || nproc 2>/dev/null || echo 4)"
make -j"${JOBS}"

echo "[sync-pdftex-src] Done. Built baseline:"
./texk/web2c/pdftex --version | head -n 3
