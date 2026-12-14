//! Cargo runs a build script through the workspace wrapper too, which must
//! not mutate it.

fn main() {
    println!("cargo:rustc-env=SMOKE_ANSWER={}", 40 + 2);
}
