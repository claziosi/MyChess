//! Compiles Stockfish (vendor/, GPLv3) and the MyChess glue (cpp/shim.cpp).
//!
//! The NNUE network (about 100 MB) is not in git: it is looked up in
//! `MYCHESS_SF_NET`, then `stockfish/nets/`, and downloaded there once when
//! missing. Desktop Linux/Windows builds compile it into the executable;
//! Apple and Android builds ship it next to the app (bundle resources, APK
//! assets) so that it is stored once whatever the number of architectures.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Must match `EvalFileDefaultName` in vendor/evaluate.h.
const NET: &str = "nn-1a298aa575a0.nnue";

const URLS: [&str; 3] = [
    "https://tests.stockfishchess.org/api/nn/",
    "https://media.githubusercontent.com/media/official-stockfish/networks/master/",
    "https://github.com/official-stockfish/networks/raw/master/",
];

fn sha_ok(path: &Path) -> bool {
    let want = &NET[3..15];
    for (cmd, args) in [("sha256sum", vec![]), ("shasum", vec!["-a", "256"])] {
        if let Ok(out) = Command::new(cmd).args(&args).arg(path).output() {
            if out.status.success() {
                return String::from_utf8_lossy(&out.stdout).starts_with(want);
            }
        }
    }
    // No checksum tool: at least check the size.
    path.metadata()
        .map(|m| m.len() > 10_000_000)
        .unwrap_or(false)
}

fn find_or_fetch_net(manifest: &Path) -> PathBuf {
    if let Ok(p) = env::var("MYCHESS_SF_NET") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return p;
        }
    }
    let dir = manifest.join("nets");
    let path = dir.join(NET);
    if path.is_file()
        && path
            .metadata()
            .map(|m| m.len() > 10_000_000)
            .unwrap_or(false)
    {
        return path;
    }
    std::fs::create_dir_all(&dir).unwrap();
    let tmp = dir.join(format!("{NET}.part"));
    for base in URLS {
        let url = format!("{base}{NET}");
        println!("cargo:warning=Downloading the Stockfish network from {url}");
        let ok = Command::new("curl")
            .args(["-fsSL", "--retry", "2", "--max-time", "900", "-o"])
            .arg(&tmp)
            .arg(&url)
            .status()
            .is_ok_and(|s| s.success());
        if ok && sha_ok(&tmp) {
            std::fs::rename(&tmp, &path).unwrap();
            return path;
        }
        let _ = std::fs::remove_file(&tmp);
    }
    panic!(
        "Stockfish network {NET} not found and could not be downloaded. \
         Run tools/fetch-stockfish-net.sh, set MYCHESS_SF_NET, or build without \
         Stockfish: cargo build --no-default-features"
    );
}

/// Where the C++ compiler would take `file` from, if it knows it.
fn compiler_file(b: &cc::Build, file: &str) -> Option<PathBuf> {
    let out = b
        .get_compiler()
        .to_command()
        .arg(format!("-print-file-name={file}"))
        .output()
        .ok()?;
    let path = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    path.is_absolute().then_some(path)
}

/// Links C++ runtime archives statically, found where the compiler keeps them.
fn link_static_from_compiler(b: &cc::Build, libs: &[&str]) {
    for lib in libs {
        if let Some(dir) = compiler_file(b, &format!("lib{lib}.a"))
            .as_deref()
            .and_then(Path::parent)
        {
            println!("cargo:rustc-link-search=native={}", dir.display());
        }
        println!("cargo:rustc-link-lib=static={lib}");
    }
}

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let target = env::var("TARGET").unwrap();
    let arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap();
    let os = env::var("CARGO_CFG_TARGET_OS").unwrap();
    let ptr_width = env::var("CARGO_CFG_TARGET_POINTER_WIDTH").unwrap();
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=cpp");
    println!("cargo:rerun-if-changed=vendor");
    println!("cargo:rerun-if-env-changed=MYCHESS_SF_NET");

    let net = find_or_fetch_net(&manifest);
    // Packaging scripts (Apple bundle, Android assets) copy it from here.
    println!("cargo:net={}", net.display());

    // std::filesystem needs iOS 13 / macOS 10.15.
    if os == "ios" && env::var_os("IPHONEOS_DEPLOYMENT_TARGET").is_none() {
        env::set_var("IPHONEOS_DEPLOYMENT_TARGET", "13.0");
    }
    if os == "macos" && env::var_os("MACOSX_DEPLOYMENT_TARGET").is_none() {
        env::set_var("MACOSX_DEPLOYMENT_TARGET", "11.0");
    }

    let vendor = manifest.join("vendor");
    let mut b = cc::Build::new();
    b.cpp(true)
        .std("c++17")
        .include(&vendor)
        .opt_level(3)
        .debug(false)
        .warnings(false)
        .define("NDEBUG", None)
        .define("MYCHESS_EMBEDDED", None)
        .flag_if_supported("-fno-exceptions")
        .flag_if_supported("-funroll-loops");

    // Large constexpr tables.
    if b.get_compiler().is_like_clang() {
        b.flag("-fconstexpr-steps=500000000");
    } else if b.get_compiler().is_like_gnu() {
        b.flag("-fconstexpr-ops-limit=500000000");
    }

    if ptr_width == "64" {
        b.define("IS_64BIT", None);
    }
    match arch.as_str() {
        "x86_64" => {
            // AVX2 (Intel Haswell 2013+, AMD 2015+). The app checks the CPU
            // before starting the engine.
            for d in [
                "USE_POPCNT",
                "USE_SSE2",
                "USE_SSSE3",
                "USE_SSE41",
                "USE_AVX2",
            ] {
                b.define(d, None);
            }
            for f in [
                "-msse3", "-mssse3", "-msse4.1", "-mpopcnt", "-mavx2", "-mbmi",
            ] {
                b.flag(f);
            }
        }
        "aarch64" => {
            b.define("USE_POPCNT", None).define("USE_NEON", Some("8"));
            // Every Apple Silicon Mac has the dot product instructions.
            if os == "macos" {
                b.flag("-march=armv8.2-a+dotprod")
                    .define("USE_NEON_DOTPROD", None);
            }
        }
        _ => {
            // armv7 and others: portable code.
            b.define("NO_PREFETCH", None);
        }
    }

    let embed_net = !(os == "android" || os == "ios" || os == "macos");
    if embed_net {
        let p = net.display().to_string().replace('\\', "/");
        b.define("MYCHESS_INCBIN_NET", Some(format!("\"{p}\"").as_str()));
        println!("cargo:rerun-if-changed={}", net.display());
        println!("cargo:rustc-cfg=sf_net_compiled_in");
    }
    println!("cargo::rustc-check-cfg=cfg(sf_net_compiled_in)");

    if os == "android" {
        // Static libc++: the APK carries no libc++_shared.so.
        b.cpp_link_stdlib(None);
        // NDK layout: <llvm>/bin/<clang++> and <llvm>/sysroot/usr/lib/<triple>.
        let ndk_triple = match arch.as_str() {
            "arm" => "arm-linux-androideabi".to_string(),
            a => format!("{a}-linux-android"),
        };
        let ndk_lib_dir = b
            .get_compiler()
            .path()
            .parent()
            .and_then(|p| p.parent())
            .map(|llvm| llvm.join("sysroot/usr/lib").join(&ndk_triple));
        // That NDK folder must NOT become a link search path: it also holds
        // the static libc.a, libm.a and libdl.a, which would then be picked
        // for -lc/-lm/-ldl before the API-level libc.so. armv7 fails to link
        // ("__aeabi_memcpy@@LIBC_N has undefined version LIBC_N") and the
        // other ABIs would embed a static libc. Copy only the two C++ archives
        // into OUT_DIR and search there.
        let out = PathBuf::from(env::var("OUT_DIR").unwrap());
        for lib in ["c++_static", "c++abi"] {
            let name = format!("lib{lib}.a");
            let src = compiler_file(&b, &name)
                .filter(|p| p.is_file())
                .or_else(|| ndk_lib_dir.as_ref().map(|d| d.join(&name)))
                .filter(|p| p.is_file())
                .unwrap_or_else(|| panic!("{name} not found in the Android NDK"));
            std::fs::copy(&src, out.join(&name))
                .unwrap_or_else(|e| panic!("copy {}: {e}", src.display()));
            println!("cargo:rustc-link-lib=static={lib}");
        }
        println!("cargo:rustc-link-search=native={}", out.display());
    }

    if target.contains("windows-gnu") {
        // Stockfish needs std::thread: use the POSIX-threads MinGW when there.
        if env::var_os("CXX_x86_64_pc_windows_gnu").is_none()
            && Command::new("x86_64-w64-mingw32-g++-posix")
                .arg("--version")
                .output()
                .is_ok()
        {
            b.compiler("x86_64-w64-mingw32-g++-posix");
        }
        // Link the C++ runtime statically: a single .exe, no MinGW DLLs.
        b.cpp_link_stdlib(None);
        link_static_from_compiler(&b, &["stdc++", "winpthread"]);
    }

    let mut files = vec![manifest.join("cpp/shim.cpp")];
    for f in [
        "attacks.cpp",
        "benchmark.cpp",
        "bitboard.cpp",
        "evaluate.cpp",
        "misc.cpp",
        "movegen.cpp",
        "movepick.cpp",
        "position.cpp",
        "search.cpp",
        "thread.cpp",
        "timeman.cpp",
        "tt.cpp",
        "uci.cpp",
        "ucioption.cpp",
        "tune.cpp",
        "syzygy/tbprobe.cpp",
        "nnue/nnue_accumulator.cpp",
        "nnue/nnue_misc.cpp",
        "nnue/network.cpp",
        "nnue/features/half_ka_v2_hm.cpp",
        "nnue/features/full_threats.cpp",
        "nnue/features/pp_3wide.cpp",
        "engine.cpp",
        "score.cpp",
        "memory.cpp",
    ] {
        files.push(vendor.join(f));
    }
    b.files(&files);
    b.compile("stockfish");

    if os == "linux" {
        println!("cargo:rustc-link-lib=pthread");
    }
}
