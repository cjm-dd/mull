//! A rustc that compiles Mull mutants into the crates it builds.
//!
//! Cargo runs the driver as `RUSTC_WORKSPACE_WRAPPER`, with the path of rustc
//! as its first argument, for the workspace's own crates only. The driver then
//! mutates each of them as described in `mutate.rs`. Other build systems can
//! run it in place of rustc and pass `--mull-mutate` for the crates to mutate.
//! Without either, the driver behaves as plain rustc.

#![feature(rustc_private)]

extern crate rustc_abi;
extern crate rustc_apfloat;
extern crate rustc_ast;
extern crate rustc_data_structures;
extern crate rustc_driver;
extern crate rustc_hir;
extern crate rustc_index;
extern crate rustc_infer;
extern crate rustc_interface;
extern crate rustc_middle;
extern crate rustc_parse;
extern crate rustc_session;
extern crate rustc_span;
extern crate rustc_trait_selection;

mod bodies;
mod calls;
mod inject;
mod mutants;
mod mutate;
mod thir;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::OnceLock;

use rustc_interface::interface;
use rustc_session::config::{ErrorOutputType, Input};
use rustc_session::EarlyDiagCtxt;

/// Asks the driver to mutate the crate when it runs in place of rustc.
const MUTATE_FLAG: &str = "--mull-mutate";

/// `--mull-exclude-prefix=<path>`: no source under the relative path `<path>`
/// is mutated. A build system that keeps other projects' sources under a
/// relative path, as Bazel keeps them under `external`, passes it.
const EXCLUDE_PREFIX_FLAG: &str = "--mull-exclude-prefix=";

/// The prefixes `--mull-exclude-prefix` gave, set once before compiling.
static EXCLUDED_PREFIXES: OnceLock<Vec<PathBuf>> = OnceLock::new();

struct Callbacks {
    mutate: bool,
}

/// Whether `path` is a source of the project being built rather than of a
/// dependency, the standard library or a generated file. Cargo names the
/// workspace's sources by relative paths and every other crate's by absolute
/// ones, as rustc names the standard library's. A relative path under a
/// `--mull-exclude-prefix` doesn't count either.
pub(crate) fn first_party(path: &Path) -> bool {
    path.is_relative()
        && !EXCLUDED_PREFIXES
            .get()
            .is_some_and(|prefixes| prefixes.iter().any(|prefix| path.starts_with(prefix)))
}

impl rustc_driver::Callbacks for Callbacks {
    fn config(&mut self, config: &mut interface::Config) {
        // Cargo runs a package's build script through the workspace wrapper,
        // and the mutants of a build script are never tested.
        let build_script = config
            .opts
            .crate_name
            .as_deref()
            .is_some_and(|name| name.starts_with("build_script_"));
        self.mutate &=
            !build_script && matches!(&config.input, Input::File(path) if first_party(path));
        if self.mutate {
            config.override_queries = Some(mutate::override_queries);
        }
    }

    fn after_crate_root_parsing(
        &mut self,
        compiler: &interface::Compiler,
        krate: &mut rustc_ast::Crate,
    ) -> rustc_driver::Compilation {
        if self.mutate && inject::inject_runtime(&compiler.sess, krate) {
            mutate::enable();
        }
        rustc_driver::Compilation::Continue
    }
}

/// Whether `arg` is the path of the rustc that Cargo passes a
/// `RUSTC_WORKSPACE_WRAPPER` before rustc's own arguments. Any path whose file
/// stem is `rustc` counts.
fn is_rustc(arg: &str) -> bool {
    Path::new(arg)
        .file_stem()
        .is_some_and(|stem| stem == "rustc")
}

fn main() -> ExitCode {
    let early_dcx = EarlyDiagCtxt::new(ErrorOutputType::default());
    rustc_driver::init_rustc_env_logger(&early_dcx);
    // The driver's own rewrites are the likelier cause than rustc's code.
    rustc_driver::install_ice_hook("https://github.com/mull-project/mull/issues", |_| ());

    let raw = rustc_driver::args::raw_args(&early_dcx);
    let (program, mut rest) = raw.split_first().expect("argv[0] is missing");
    let wrapper = rest.first().is_some_and(|arg| is_rustc(arg));
    if wrapper {
        rest = &rest[1..];
    }
    // Build systems may pass most flags in an @file, so expand it to find ours.
    let mut args = rustc_driver::args::arg_expand_all(&early_dcx, rest);
    let mutate = wrapper || args.iter().any(|arg| arg == MUTATE_FLAG);
    let prefixes = args
        .iter()
        .filter_map(|arg| arg.strip_prefix(EXCLUDE_PREFIX_FLAG))
        .map(PathBuf::from)
        .collect();
    EXCLUDED_PREFIXES
        .set(prefixes)
        .expect("the prefixes are set once");
    args.retain(|arg| arg != MUTATE_FLAG && !arg.starts_with(EXCLUDE_PREFIX_FLAG));
    args.insert(0, program.clone());

    let mut callbacks = Callbacks { mutate };
    rustc_driver::catch_with_exit_code(|| rustc_driver::run_compiler(&args, &mut callbacks))
}
