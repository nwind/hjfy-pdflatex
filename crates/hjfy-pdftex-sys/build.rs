use std::env;
use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let workspace_root = manifest_dir.parent().unwrap().parent().unwrap().to_path_buf();
    let target = env::var("TARGET").unwrap_or_default();
    let host = env::var("HOST").unwrap_or_default();
    let tl_build = if let Ok(custom) = env::var("HJFY_TL_BUILD_DIR") {
        PathBuf::from(custom)
    } else if !target.is_empty() && target != host {
        workspace_root.join(format!("tmp/tl-build-{target}"))
    } else {
        workspace_root.join("tmp/tl-build")
    };
    let tl_src = workspace_root.join("tmp/texlive-20260301-source");
    let csrc_dir = manifest_dir.join("csrc");
    let ffi_include = workspace_root.join("crates/hjfy-cjk-ffi/include");

    println!("cargo:rerun-if-env-changed=HJFY_TL_BUILD_DIR");

    for file in [
        "csrc/pdftex0.c",
        "csrc/pdftexini.c",
        "csrc/pdftex-pool.c",
        "csrc/pdftexd.h",
        "csrc/pdftexcoerce.h",
        "csrc/hjfy_pdftex_hooks.h",
        "csrc/hjfy_pdftex_entry.c",
    ] {
        println!("cargo:rerun-if-changed={file}");
    }
    println!(
        "cargo:rerun-if-changed={}",
        ffi_include.join("hjfy_cjk.h").display()
    );

    let mut build = cc::Build::new();
    build
        .include(&csrc_dir)
        .include(&ffi_include)
        .include(tl_build.join("texk/web2c"))
        .include(tl_src.join("texk/web2c"))
        .include(tl_src.join("texk/web2c/pdftexdir"))
        .include(tl_src.join("texk/web2c/libmd5"))
        .include(tl_src.join("texk/web2c/synctexdir"))
        .include(tl_build.join("texk"))
        .include(tl_src.join("texk"))
        .include(tl_build.join("libs/zlib/include"))
        .include(tl_build.join("libs/libpng/include"))
        .include(tl_build.join("libs/xpdf"))
        .define("HAVE_CONFIG_H", None)
        .define("__SyncTeX__", None)
        .define("SYNCTEX_ENGINE_H", "\"synctex-pdftex.h\"")
        .define("HJFY_CJK", "1")
        .warnings(false)
        .file(csrc_dir.join("hjfy_pdftex_entry.c"))
        .file(csrc_dir.join("pdftexini.c"))
        .file(csrc_dir.join("pdftex0.c"))
        .file(csrc_dir.join("pdftex-pool.c"))
        .file(tl_src.join("texk/web2c/synctexdir/synctex.c"));

    build.compile("hjfy_pdftex_core");

    // Link prebuilt TeX Live 2026 static support libraries (order matters on Unix linkers).
    println!(
        "cargo:rustc-link-search=native={}",
        tl_build.join("texk/web2c").display()
    );
    println!(
        "cargo:rustc-link-search=native={}",
        tl_build.join("texk/web2c/lib").display()
    );
    println!(
        "cargo:rustc-link-search=native={}",
        tl_build.join("texk/kpathsea/.libs").display()
    );
    println!(
        "cargo:rustc-link-search=native={}",
        tl_build.join("libs/xpdf").display()
    );
    println!(
        "cargo:rustc-link-search=native={}",
        tl_build.join("libs/libpng").display()
    );
    println!(
        "cargo:rustc-link-search=native={}",
        tl_build.join("libs/zlib").display()
    );

    println!("cargo:rustc-link-lib=static=pdftex");
    println!("cargo:rustc-link-lib=static=md5");
    println!("cargo:rustc-link-lib=static=png");
    println!("cargo:rustc-link-lib=static=z");
    println!("cargo:rustc-link-lib=static=xpdf");
    println!("cargo:rustc-link-lib=static=kpathsea");

    // `texk/web2c/lib/lib.a` does not follow the `lib<name>.a` convention;
    // copy it to OUT_DIR as `libweb2c.a` so Cargo links it in dependents.
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let web2c_lib = out_dir.join("libweb2c.a");
    std::fs::copy(tl_build.join("texk/web2c/lib/lib.a"), &web2c_lib)
        .expect("copy web2c lib.a to OUT_DIR/libweb2c.a");
    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-lib=static=web2c");

    // xpdf is C++, so link the platform C++ standard library.
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "macos" {
        println!("cargo:rustc-link-lib=dylib=c++");
    } else if target_os == "linux" {
        // When linking with `zig c++`, Zig automatically links its C++ runtime;
        // set HJFY_LINUX_CXX_LIB=none to avoid passing `-lstdc++` when using zig c++.
        let cxx_lib = env::var("HJFY_LINUX_CXX_LIB").unwrap_or_else(|_| "stdc++".to_owned());
        if cxx_lib != "none" && !cxx_lib.is_empty() {
            println!("cargo:rustc-link-lib=dylib={cxx_lib}");
        }
        println!("cargo:rustc-link-lib=dylib=m");
    }
}
