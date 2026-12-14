//! Links the driver against the toolchain's `lib` directory, which holds the
//! LLVM library that `librustc_driver` needs, and finds both there at run time
//! through an RPATH. rustup puts that directory on the library path only for
//! the commands it runs itself.

use std::process::Command;

fn main() {
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    let output = Command::new(&rustc)
        .args(["--print", "sysroot"])
        .output()
        .unwrap_or_else(|e| panic!("cannot run {rustc}: {e}"));
    assert!(output.status.success(), "{rustc} --print sysroot failed");
    let sysroot = String::from_utf8(output.stdout).expect("the sysroot is not UTF-8");
    let lib = std::path::Path::new(sysroot.trim()).join("lib");
    println!("cargo:rustc-link-search=native={}", lib.display());
    println!("cargo:rustc-link-arg-bins=-Wl,-rpath,{}", lib.display());
    println!("cargo:rerun-if-env-changed=RUSTC");
}
