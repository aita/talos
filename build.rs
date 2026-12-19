//! Build script: export the VPI C API from the talos binary so that VPI
//! modules loaded at run time (`-m`, `--vpi`) resolve vpi_* against it, and
//! compile the variadic VPI entry points, which are written in C.

use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=src/c/vpi_varargs.c");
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
    let obj = out.join("vpi_varargs.o");
    let lib = out.join("libtalos_vpi_c.a");
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let ok = Command::new(&cc)
        .args(["-O2", "-fPIC", "-c", "src/c/vpi_varargs.c", "-o"])
        .arg(&obj)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
        && Command::new(std::env::var("AR").unwrap_or_else(|_| "ar".into()))
            .arg("crs")
            .arg(&lib)
            .arg(&obj)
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
