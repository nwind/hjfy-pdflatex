#!/usr/bin/env bash
# Cross-compile `hjfy-pdflatex` for Linux x86_64 (`x86_64-unknown-linux-gnu`)
# from macOS using Zig (`zig cc` / `zig c++` / `zig ar` / `zig ranlib`).
#
# Prerequisites:
#   - brew install zig
#   - rustup target add x86_64-unknown-linux-gnu
#   - ./scripts/sync-pdftex-src.sh (or TeX Live 2026 source in tmp/texlive-20260301-source)
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
TARGET="x86_64-unknown-linux-gnu"
ZIG_TARGET="${ZIG_LINUX_TARGET:-x86_64-linux-gnu}"
ZIG_BIN="$(command -v zig)"
TOOL_DIR="${ROOT_DIR}/tmp/linux-toolchain"
TL_SRC="${ROOT_DIR}/tmp/texlive-20260301-source"
TL_BUILD="${ROOT_DIR}/tmp/tl-build-${TARGET}"

if [[ ! -d "${TL_SRC}" ]]; then
  echo "[build-linux] TeX Live 2026 source missing at ${TL_SRC}; run ./scripts/sync-pdftex-src.sh first." >&2
  exit 1
fi

rm -rf "${TOOL_DIR}"
mkdir -p "${TOOL_DIR}"

CC_WRAP="${TOOL_DIR}/${TARGET}-cc"
CXX_WRAP="${TOOL_DIR}/${TARGET}-cxx"
AR_WRAP="${TOOL_DIR}/${TARGET}-ar"
RANLIB_WRAP="${TOOL_DIR}/${TARGET}-ranlib"

cat > "${CC_WRAP}" << EOF
#!/usr/bin/env bash
args=()
for arg in "\$@"; do
  case "\$arg" in
    --target=x86_64-unknown-linux-gnu) ;;
    *) args+=("\$arg") ;;
  esac
done
exec "${ZIG_BIN}" cc -target ${ZIG_TARGET} "\${args[@]}"
EOF

cat > "${CXX_WRAP}" << EOF
#!/usr/bin/env bash
args=()
for arg in "\$@"; do
  case "\$arg" in
    --target=x86_64-unknown-linux-gnu) ;;
    *) args+=("\$arg") ;;
  esac
done
exec "${ZIG_BIN}" c++ -target ${ZIG_TARGET} "\${args[@]}"
EOF

cat > "${AR_WRAP}" << EOF
#!/usr/bin/env bash
exec "${ZIG_BIN}" ar "\$@"
EOF

cat > "${RANLIB_WRAP}" << EOF
#!/usr/bin/env bash
exec "${ZIG_BIN}" ranlib "\$@"
EOF

chmod +x "${CC_WRAP}" "${CXX_WRAP}" "${AR_WRAP}" "${RANLIB_WRAP}"

JOBS="$(sysctl -n hw.ncpu 2>/dev/null || nproc 2>/dev/null || echo 4)"

if [[ ! -f "${TL_BUILD}/texk/web2c/libpdftex.a" ]]; then
  echo "[build-linux] Cross-compiling TeX Live 2026 static libraries into ${TL_BUILD}..."
  rm -rf "${TL_BUILD}"
  mkdir -p "${TL_BUILD}"
  (
    cd "${TL_BUILD}"
    export PATH="${TOOL_DIR}:${PATH}"
    export CC="${CC_WRAP}"
    export CXX="${CXX_WRAP}"
    export AR="${AR_WRAP}"
    export RANLIB="${RANLIB_WRAP}"
    export BUILDCC="/usr/bin/cc"
    export BUILDCXX="/usr/bin/c++"
    "${TL_SRC}/configure" \
      --build="$(uname -m)-apple-darwin" \
      --host="${TARGET}" \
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
      --prefix="${ROOT_DIR}/tmp/tl-install-${TARGET}"

    make -j"${JOBS}" AR="${AR_WRAP}" RANLIB="${RANLIB_WRAP}"
  )
fi

echo "[build-linux] Building Rust binary for ${TARGET}..."
cd "${ROOT_DIR}"
CC_x86_64_unknown_linux_gnu="${CC_WRAP}" \
CXX_x86_64_unknown_linux_gnu="${CXX_WRAP}" \
AR_x86_64_unknown_linux_gnu="${AR_WRAP}" \
CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER="${CXX_WRAP}" \
HJFY_TL_BUILD_DIR="${TL_BUILD}" \
HJFY_LINUX_CXX_LIB="none" \
cargo build --release --target "${TARGET}" --bin hjfy-pdflatex

OUT_BIN="${ROOT_DIR}/target/${TARGET}/release/hjfy-pdflatex"
echo "[build-linux] Success: ${OUT_BIN}"
file "${OUT_BIN}"
ls -lh "${OUT_BIN}"
