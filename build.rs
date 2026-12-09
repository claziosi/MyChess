//! Embeds the application icon in the Windows executable (MinGW `windres`).
use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=assets/icon/icon.ico");
    println!("cargo:rerun-if-changed=build.rs");
    let target = env::var("TARGET").unwrap_or_default();
    // armv7 Android: Rust's compiler_builtins exports __aeabi_mem* with a
    // LIBC_N version that lld rejects under --no-undefined-version once the
    // C++ runtime (Stockfish) pulls them in.
    if target == "armv7-linux-androideabi" {
        println!("cargo:rustc-link-arg=--undefined-version");
    }
    if !target.contains("windows") {
        return;
    }
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let ico = manifest.join("assets/icon/icon.ico");
    let rc = out.join("mychess.rc");
    let ico_path = ico.display().to_string().replace('\\', "/");
    std::fs::write(&rc, format!("1 ICON \"{ico_path}\"\n")).unwrap();

    if target.ends_with("-gnu") {
        // Cross-compilation from Linux, or MinGW on Windows.
        let windres = if cfg!(windows) {
            "windres".to_string()
        } else {
            "x86_64-w64-mingw32-windres".to_string()
        };
        let obj = out.join("mychess-icon.o");
        let status = Command::new(&windres)
            .arg(&rc)
            .arg("-O")
            .arg("coff")
            .arg("-o")
            .arg(&obj)
            .status();
        match status {
            Ok(s) if s.success() => {
                println!("cargo:rustc-link-arg-bins={}", obj.display());
            }
            _ => println!("cargo:warning={windres} not found: the .exe has no icon"),
        }
    } else {
        // MSVC: rc.exe from the Windows SDK, when it is on the PATH.
        let res = out.join("mychess-icon.res");
        let ok = Command::new("rc.exe")
            .arg("/nologo")
            .arg("/fo")
            .arg(&res)
            .arg(&rc)
            .status()
            .is_ok_and(|s| s.success());
        if ok {
            println!("cargo:rustc-link-arg-bins={}", res.display());
        } else {
            println!("cargo:warning=rc.exe not found: the .exe has no icon");
        }
    }
}
