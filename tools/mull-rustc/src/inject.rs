//! The switch that mutant code calls, added to each mutated crate.

use rustc_ast::{Crate, MetaItem, MetaItemInner};
use rustc_parse::parser::{AllowConstBlockItems, ForceCollect};
use rustc_session::config::CrateType;
use rustc_session::lint::Level;
use rustc_session::Session;
use rustc_span::{sym, FileName};

/// The module's path from the crate root, which `mutate` looks up.
pub(crate) const MODULE: &str = "__mull_rust";
pub(crate) const FUNCTION: &str = "active";

/// `mull-runner` enables a mutant by setting the environment variable named by
/// its identifier to `1`. On first use, the runtime hashes the name of each
/// such variable that starts with `rust_`. Mutant code passes `active` its
/// identifier's hash, which `mutants::hash` computes the same way.
///
/// `active` is public so that it stays exported when another crate
/// instantiates a mutated generic. The runtime's paths are absolute so that it
/// compiles in a crate without the prelude. The lints a crate may deny are
/// allowed. Mutant code takes its lint levels from `__mull_rust`, which allows
/// `arithmetic_overflow`. A mutant's constant overflow is therefore not a
/// compile error.
const RUNTIME: &str = r#"
#[doc(hidden)]
#[allow(
    warnings,
    arithmetic_overflow,
    unconditional_panic,
    dead_code,
    missing_docs,
    unreachable_pub,
    unused_qualifications,
    unused_results,
    clippy::all,
    clippy::pedantic,
)]
pub mod __mull_rust {
    // mull-rust: constructor

    #[inline(never)]
    pub fn active(mutant: u64) -> bool {
        enabled().contains(&mutant)
    }

    /// The hashes of the mutants whose environment variables are `1`.
    fn enabled() -> &'static [u64] {
        static ENABLED: ::std::sync::OnceLock<::std::vec::Vec<u64>> = ::std::sync::OnceLock::new();
        ENABLED.get_or_init(|| {
            let mut enabled = ::std::vec::Vec::new();
            for (name, value) in ::std::env::vars_os() {
                if value != *"1" {
                    continue;
                }
                if let ::std::option::Option::Some(name) = name.to_str() {
                    if name.starts_with("rust_") {
                        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
                        for byte in name.bytes() {
                            hash = (hash ^ byte as u64).wrapping_mul(0x0100_0000_01b3);
                        }
                        enabled.push(hash);
                    }
                }
            }
            enabled
        })
    }
}
"#;

const CONSTRUCTOR_MARKER: &str = "    // mull-rust: constructor\n";

/// Sets the runtime's state before `main`. A child that a multi-threaded test
/// forks without `exec` must not allocate or lock. A crate that forbids
/// `unsafe_code` can't hold the constructor. Its runtime sets the state on first
/// use instead.
const CONSTRUCTOR: &str = r#"
    #[cfg(target_os = "linux")]
    #[allow(unsafe_code)]
    #[used]
    #[unsafe(link_section = ".init_array")]
    static INIT: extern "C" fn() = init;

    extern "C" fn init() {
        let _ = enabled();
    }
"#;

/// Whether the crate forbids `unsafe_code`, which makes even
/// `#[allow(unsafe_code)]` an error. A `forbid` inside a `cfg_attr` counts
/// whatever the `cfg_attr`'s predicate. The driver adds the runtime before
/// expansion evaluates the predicate. Leaving out the constructor only gives
/// up fork safety.
fn forbids_unsafe_code(sess: &Session, krate: &Crate) -> bool {
    fn forbids(meta: &MetaItem) -> bool {
        let list = meta.meta_item_list().unwrap_or_default();
        if meta.has_name(sym::forbid) {
            list.iter().any(|lint| {
                lint.name()
                    .is_some_and(|name| name.as_str() == "unsafe_code")
            })
        } else {
            meta.has_name(sym::cfg_attr)
                && list
                    .iter()
                    .skip(1)
                    .filter_map(MetaItemInner::meta_item)
                    .any(forbids)
        }
    }
    sess.opts
        .lint_opts
        .iter()
        .any(|(name, level)| name == "unsafe_code" && matches!(level, Level::Forbid))
        || krate
            .attrs
            .iter()
            .filter_map(|attr| attr.meta())
            .any(|meta| forbids(&meta))
}

/// Adds the runtime to `krate`, or returns false when the crate cannot be
/// mutated: a proc macro exports nothing else, and the runtime needs std.
pub(crate) fn inject_runtime(sess: &Session, krate: &mut Crate) -> bool {
    if sess.opts.crate_types.contains(&CrateType::ProcMacro)
        || krate
            .attrs
            .iter()
            .any(|attr| attr.has_name(sym::no_std) || attr.has_name(sym::no_core))
    {
        return false;
    }
    assert!(
        RUNTIME.contains(CONSTRUCTOR_MARKER),
        "the runtime lost its constructor marker"
    );
    let constructor = if forbids_unsafe_code(sess, krate) {
        ""
    } else {
        CONSTRUCTOR
    };
    let name = FileName::Custom("mull-rust-runtime".into());
    let mut parser = match rustc_parse::new_parser_from_source_str(
        &sess.psess,
        name,
        RUNTIME.replace(CONSTRUCTOR_MARKER, constructor),
        rustc_parse::lexer::StripTokens::Nothing,
    ) {
        Ok(parser) => parser,
        Err(diags) => {
            for diag in diags {
                diag.emit();
            }
            return false;
        }
    };
    loop {
        match parser.parse_item(ForceCollect::No, AllowConstBlockItems::No) {
            Ok(Some(item)) => krate.items.push(item),
            Ok(None) => return true,
            Err(diag) => {
                diag.emit();
                return false;
            }
        }
    }
}
