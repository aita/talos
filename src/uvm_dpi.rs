//! `--uvm-dpi`: UVM's own DPI-C code (`src/dpi/uvm_dpi.cc` of the UVM
//! library: regular expressions, the command-line helpers and the HDL
//! backdoor `uvm_hdl_*` routines) compiled with the system C++ compiler into
//! a shared library that is cached and loaded like an `--sv-lib` library.
//!
//! UVM picks its backdoor code by simulator; its VCS variant (`-DVCS`) uses
//! only standard VPI routines and a `vcsuser.h` header, which talos provides
//! (empty) with its other C headers (contrib/dpi, embedded here). The
//! library is rebuilt when the UVM DPI sources, the headers, the compiler or
//! the talos version change.

use crate::cli::Opts;
use std::path::{Path, PathBuf};
use std::process::Command;

/// the C headers given to the compiler
const HEADERS: &[(&str, &str)] = &[
    ("svdpi.h", include_str!("../contrib/dpi/svdpi.h")),
    ("vpi_user.h", include_str!("../contrib/dpi/vpi_user.h")),
    ("sv_vpi_user.h", include_str!("../contrib/dpi/sv_vpi_user.h")),
    ("veriuser.h", include_str!("../contrib/dpi/veriuser.h")),
    ("vcsuser.h", include_str!("../contrib/dpi/vcsuser.h")),
];

/// the UVM source directory (the one holding uvm_pkg.sv and dpi/): that of
/// a uvm_pkg.sv being compiled, an include directory, or $UVM_HOME/src
fn uvm_src(o: &Opts) -> Option<PathBuf> {
    let ok = |d: &Path| d.join("dpi").join("uvm_dpi.cc").is_file();
    let from_files = o.files.iter().filter(|f| f.file_name().is_some_and(|n| n == "uvm_pkg.sv")).filter_map(|f| f.parent().map(Path::to_path_buf));
    let from_env = std::env::var_os("UVM_HOME").map(|h| PathBuf::from(h).join("src"));
    from_files.chain(o.incdirs.iter().cloned()).chain(from_env).find(|d| ok(d))
}

/// where built libraries are kept
fn cache_dir() -> PathBuf {
    let env = |n: &str| std::env::var_os(n).filter(|v| !v.is_empty()).map(PathBuf::from);
    env("TALOS_CACHE_DIR")
        .or_else(|| env("XDG_CACHE_HOME").map(|d| d.join("talos")))
        .or_else(|| env("HOME").map(|d| d.join(".cache").join("talos")))
        .unwrap_or_else(|| std::env::temp_dir().join("talos-cache"))
}

/// 64-bit FNV-1a
fn fnv(h: &mut u64, bytes: &[u8]) {
    for b in bytes {
        *h ^= *b as u64;
        *h = h.wrapping_mul(0x100_0000_01b3);
    }
    // separate the fields hashed one after the other
    *h ^= 0xff;
    *h = h.wrapping_mul(0x100_0000_01b3);
}

/// the library for the UVM sources of this run: built unless cached
pub fn library(o: &Opts) -> Result<PathBuf, String> {
    let src = uvm_src(o).ok_or("error: --uvm-dpi: cannot find UVM's dpi/uvm_dpi.cc (compile uvm_pkg.sv of the UVM sources, add their directory with +incdir+, or set UVM_HOME)")?;
    let cxx = std::env::var("CXX").ok().filter(|c| !c.trim().is_empty()).unwrap_or_else(|| "c++".to_string());
    let flags = ["-shared", "-fPIC", "-O2", "-w", "-DVCS"];
    // the key: talos version, compiler, flags, headers and UVM DPI sources
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    fnv(&mut h, env!("CARGO_PKG_VERSION").as_bytes());
    fnv(&mut h, cxx.as_bytes());
    // (the path too: messages of the C code name its files)
    fnv(&mut h, src.to_string_lossy().as_bytes());
    for f in flags {
        fnv(&mut h, f.as_bytes());
    }
    for (n, t) in HEADERS {
        fnv(&mut h, n.as_bytes());
        fnv(&mut h, t.as_bytes());
    }
    let dpi = src.join("dpi");
    let mut names: Vec<PathBuf> = std::fs::read_dir(&dpi).map_err(|e| format!("error: --uvm-dpi: {}: {}", dpi.display(), e))?.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.is_file()).collect();
    names.sort();
    for p in &names {
        fnv(&mut h, p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default().as_bytes());
        fnv(&mut h, &std::fs::read(p).map_err(|e| format!("error: --uvm-dpi: {}: {}", p.display(), e))?);
    }
    let dir = cache_dir();
    let lib = dir.join(format!("uvm_dpi-{:016x}.so", h));
    if lib.is_file() {
        return Ok(lib);
    }
    let inc = dir.join(format!("include-{:016x}.{}", h, std::process::id()));
    let mk = |p: &Path| std::fs::create_dir_all(p).map_err(|e| format!("error: --uvm-dpi: cannot create {}: {}", p.display(), e));
    mk(&inc)?;
    for (n, t) in HEADERS {
        std::fs::write(inc.join(n), t).map_err(|e| format!("error: --uvm-dpi: {}: {}", inc.join(n).display(), e))?;
    }
    // built under a temporary name, then renamed: concurrent runs never see
    // a partial library
    let tmp = dir.join(format!("uvm_dpi-{:016x}.{}.tmp", h, std::process::id()));
    let out = Command::new(&cxx)
        .args(flags)
        .arg("-I")
        .arg(&inc)
        .arg(dpi.join("uvm_dpi.cc"))
        .arg("-o")
        .arg(&tmp)
        .output()
        .map_err(|e| format!("error: --uvm-dpi: cannot run the C++ compiler '{}' (set CXX): {}", cxx, e))?;
    let _ = std::fs::remove_dir_all(&inc);
    if !out.status.success() {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("error: --uvm-dpi: compiling {} failed:\n{}", dpi.join("uvm_dpi.cc").display(), String::from_utf8_lossy(&out.stderr).trim_end()));
    }
    std::fs::rename(&tmp, &lib).map_err(|e| format!("error: --uvm-dpi: {}: {}", lib.display(), e))?;
    eprintln!("note: built the UVM DPI library {}", lib.display());
    Ok(lib)
}
