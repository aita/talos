//! Build script: export the VPI and DPI C APIs from the talos binary so that
//! VPI modules (`-m`, `--vpi`) and DPI libraries (`-sv_lib`) loaded at run
//! time resolve vpi_* / sv* against it, and compile the parts written in C
//! (the variadic VPI and svdpi.h entry points: stable Rust cannot define
//! C variadic functions).

use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=src/c/vpi_varargs.c");
    println!("cargo:rerun-if-changed=src/c/dpi.c");
    println!("cargo:rerun-if-changed=contrib/dpi/svdpi.h");
    println!("cargo:rerun-if-changed=build.rs");
    let target = std::env::var("TARGET").unwrap_or_default();
    if !target.contains("linux") && !target.contains("bsd") && !target.contains("apple") {
        println!("cargo:rustc-cfg=talos_no_vpi_c");
        println!("cargo:rustc-check-cfg=cfg(talos_no_vpi_c)");
        return;
    }
    println!("cargo:rustc-check-cfg=cfg(talos_no_vpi_c)");
    // export the binary's symbols to dlopen()ed modules
    if target.contains("apple") {
        println!("cargo:rustc-link-arg-bins=-Wl,-export_dynamic");
    } else {
        println!("cargo:rustc-link-arg-bins=-rdynamic");
        println!("cargo:rustc-link-lib=dl");
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let lib = out.join("libtalos_vpi_c.a");
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    // the variadic VPI entry points and the variadic part of svdpi.h (DPI)
    let mut objs = Vec::new();
    let mut ok = true;
    for src in ["vpi_varargs", "dpi"] {
        let obj = out.join(format!("{}.o", src));
        ok = ok
            && Command::new(&cc)
                .args(["-O2", "-fPIC", "-Icontrib/dpi", "-c", &format!("src/c/{}.c", src), "-o"])
                .arg(&obj)
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
        objs.push(obj);
    }
    let _ = std::fs::remove_file(&lib);
    let ok = ok
        && Command::new(std::env::var("AR").unwrap_or_else(|_| "ar".into()))
            .arg("crs")
            .arg(&lib)
            .args(&objs)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
    if ok {
        println!("cargo:rustc-link-search=native={}", out.display());
        println!("cargo:rustc-link-lib=static=talos_vpi_c");
    } else {
        println!("cargo:warning=no C compiler: vpi_printf/vpi_control are not variadic");
        println!("cargo:rustc-cfg=talos_no_vpi_c");
    }
}
