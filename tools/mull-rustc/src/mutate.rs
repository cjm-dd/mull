//! Builds every mutant of a function into its MIR.
//!
//! Operator mutants keep the original's operands. The driver therefore adds
//! them to the MIR that `mir_drops_elaborated_and_const_checked` provides,
//! which comes after borrow checking, the MIR lints and coverage
//! instrumentation but before optimization. For each operator the source
//! wrote, it replaces the MIR statement or overloaded operator call computing
//! it with a chain of branches:
//!
//! ```text
//! if __mull_rust::active(hash(id1)) { mutant 1 }
//! else if __mull_rust::active(hash(id2)) { mutant 2 }
//! else { original }
//! ```
//!
//! `__mull_rust::active` lists every mutant's encoding in the `.mull_mutants`
//! section, where `mull-runner` finds them.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock};

use rustc_ast::{InlineAsmOptions, InlineAsmTemplatePiece};
use rustc_data_structures::steal::Steal;
use rustc_hir::attrs::AttributeKind;
use rustc_hir::def::DefKind;
use rustc_hir::def_id::{DefId, LocalDefId, CRATE_DEF_ID};
use rustc_hir::intravisit::{self, Visitor};
use rustc_hir::{self as hir, BinOpKind};
use rustc_infer::infer::TyCtxtInferExt;
use rustc_infer::traits::{Obligation, ObligationCause};
use rustc_middle::middle::codegen_fn_attrs::CodegenFnAttrFlags;
use rustc_middle::mir::interpret::Scalar;
use rustc_middle::mir::{
    AggregateKind, AssertKind, BasicBlock, BasicBlockData, BinOp, Body, CallSource,
    ClearCrossCrate, Const, ConstOperand, InlineAsmMacro, Local, LocalDecl, Operand, Place, Rvalue,
    SourceInfo, SourceScope, SourceScopeData, SourceScopeLocalData, Statement, StatementKind,
    Terminator, TerminatorKind, UnOp, UnwindAction, UnwindTerminateReason, VarDebugInfoContents,
    WithRetag, START_BLOCK,
};
use rustc_middle::ty::{AssocKind, GenericArgsRef, TraitRef, Ty, TyCtxt, TypingEnv};
use rustc_middle::util::Providers;
use rustc_session::Session;
use rustc_span::Spanned;
use rustc_span::{FileName, RemapPathScopeComponents, Span, Symbol};
use rustc_trait_selection::traits::query::evaluate_obligation::InferCtxtExt;

use crate::mutants::{self, Computation, Location};
use crate::{bodies, calls, inject, thir};

type MirProvider = for<'tcx> fn(TyCtxt<'tcx>, LocalDefId) -> &'tcx Steal<Body<'tcx>>;

static DEFAULT_PROVIDER: OnceLock<MirProvider> = OnceLock::new();

/// Set once the runtime is in the crate. The queries are installed before the
/// crate is parsed, when the driver cannot yet tell whether it can mutate it.
static ENABLED: AtomicBool = AtomicBool::new(false);

pub(crate) fn enable() {
    ENABLED.store(true, Ordering::Relaxed);
}

pub(crate) fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub(crate) fn override_queries(_sess: &Session, providers: &mut Providers) {
    let _ = DEFAULT_PROVIDER.set(providers.queries.mir_drops_elaborated_and_const_checked);
    providers.queries.mir_drops_elaborated_and_const_checked =
        mir_drops_elaborated_and_const_checked;
    thir::override_queries(providers);
    bodies::override_queries(providers);
}

fn mir_drops_elaborated_and_const_checked(tcx: TyCtxt<'_>, def: LocalDefId) -> &Steal<Body<'_>> {
    let default = DEFAULT_PROVIDER
        .get()
        .expect("the default provider is saved first");
    let body = default(tcx, def);
    if !enabled() || !mutable(tcx, def) {
        return body;
    }
    let Some(active) = active_function(tcx) else {
        return body;
    };
    if active == def.to_def_id() {
        let mut body = body.steal();
        list_mutants(tcx, &mut body, def);
        return tcx.alloc_steal_mir(body);
    }
    let sites = sites(tcx, def);
    let mut body = body.steal();
    if body.tainted_by_errors.is_none() {
        // Before the operators, so that an overwrite follows every variant of
        // the statement it overwrites.
        overwrite_stores(tcx, &mut body, active, def);
        if !sites.is_empty() {
            rewrite(tcx, &mut body, active, &sites);
        }
    }
    tcx.alloc_steal_mir(body)
}

/// Assignments the source wrote, by the assignment's span, and `let`
/// initializers of a single binding, by the binding's span, with the
/// initializer's span. Each with the location of the value stored.
type Initializers = HashMap<Span, (Span, Location)>;

fn stores(tcx: TyCtxt<'_>, def: LocalDefId) -> (HashMap<Span, Location>, Initializers) {
    struct Collector<'tcx> {
        tcx: TyCtxt<'tcx>,
        assignments: HashMap<Span, Location>,
        initializers: Initializers,
    }

    impl<'tcx> Visitor<'tcx> for Collector<'tcx> {
        fn visit_expr(&mut self, expr: &'tcx hir::Expr<'tcx>) {
            if let hir::ExprKind::Assign(_, value, _) = expr.kind
                && !expr.span.from_expansion()
                && let Some(location) = location(self.tcx, value.span)
            {
                self.assignments.insert(expr.span, location);
            }
            intravisit::walk_expr(self, expr);
        }

        fn visit_local(&mut self, local: &'tcx hir::LetStmt<'tcx>) {
            if let Some(init) = local.init
                && let hir::PatKind::Binding(_, _, ident, None) = local.pat.kind
                && let Some(location) = location(self.tcx, init.span)
            {
                // Debug info spans `mut b` with its `mut`, and `b` without.
                self.initializers
                    .insert(local.pat.span, (init.span, location.clone()));
                self.initializers.insert(ident.span, (init.span, location));
            }
            intravisit::walk_local(self, local);
        }
    }

    let mut collector = Collector {
        tcx,
        assignments: HashMap::new(),
        initializers: HashMap::new(),
    };
    if let Some(body) = tcx.hir_maybe_body_owned_by(def) {
        collector.visit_body(body);
    }
    (collector.assignments, collector.initializers)
}

/// Mull's `assign_const` and `init_const`: after the store of a numeric
/// assignment or `let` initializer, a mutant overwrites the place with `42`.
/// The value is still computed, as when Mull mutates the store.
fn overwrite_stores<'tcx>(
    tcx: TyCtxt<'tcx>,
    body: &mut Body<'tcx>,
    active: DefId,
    def: LocalDefId,
) {
    let (assignments, initializers) = stores(tcx, def);
    if assignments.is_empty() && initializers.is_empty() {
        return;
    }
    // The locals `let` initializes, by their initializer's span. Only debug
    // info still names the bindings at this point.
    let mut bindings = HashMap::new();
    for info in &body.var_debug_info {
        if let VarDebugInfoContents::Place(place) = info.value
            && place.projection.is_empty()
            && let Some((init, _)) = initializers.get(&info.source_info.span)
        {
            bindings.insert(place.local, *init);
        }
    }
    let initializers: HashMap<Span, Location> = initializers.into_values().collect();

    enum Store {
        Statement(BasicBlock, usize),
        Call(BasicBlock),
    }
    let mut stores = Vec::new();
    for (block, data) in body.basic_blocks.iter_enumerated() {
        if data.is_cleanup {
            continue;
        }
        for (index, statement) in data.statements.iter().enumerate() {
            let StatementKind::Assign(assign) = &statement.kind else {
                continue;
            };
            let span = statement.source_info.span;
            let found = if let Some(location) = assignments.get(&span) {
                Some(("rust_assign_const", location))
            } else if assign.0.projection.is_empty() && bindings.get(&assign.0.local) == Some(&span)
            {
                initializers
                    .get(&span)
                    .map(|location| ("rust_init_const", location))
            } else {
                None
            };
            if let Some((name, location)) = found {
                stores.push((
                    Store::Statement(block, index),
                    assign.0,
                    name,
                    location.clone(),
                ));
            }
        }
        if let Some(Terminator {
            kind:
                TerminatorKind::Call {
                    destination,
                    target: Some(_),
                    ..
                },
            source_info,
            ..
        }) = &data.terminator
            && destination.projection.is_empty()
            && bindings.get(&destination.local) == Some(&source_info.span)
            && let Some(location) = initializers.get(&source_info.span)
        {
            stores.push((
                Store::Call(block),
                *destination,
                "rust_init_const",
                location.clone(),
            ));
        }
    }
    let stores: Vec<_> = stores
        .into_iter()
        .filter_map(|(store, place, name, location)| {
            let value = calls::forty_two(tcx, place.ty(&body.local_decls, tcx).ty)?;
            Some((store, place, name, location, value))
        })
        .collect();
    if stores.is_empty() {
        return;
    }

    let lint_root = tcx.local_def_id_to_hir_id(tcx.local_parent(active.expect_local()));
    let flag = body
        .local_decls
        .push(LocalDecl::new(tcx.types.bool, body.span));
    // Calls first, which move no statements, then statements, last first.
    let mut stores = stores;
    stores.sort_by_key(|(store, ..)| match *store {
        Store::Call(_) => (0, Reverse(BasicBlock::ZERO), Reverse(0)),
        Store::Statement(block, index) => (1, Reverse(block), Reverse(index)),
    });
    for (store, place, name, location, value) in stores {
        let source_info = match store {
            Store::Statement(block, index) => {
                body.basic_blocks[block].statements[index].source_info
            }
            Store::Call(block) => body.basic_blocks[block].terminator().source_info,
        };
        let mutant_scope = body.source_scopes.push(SourceScopeData {
            span: body.source_scopes[source_info.scope].span,
            parent_scope: Some(source_info.scope),
            inlined: None,
            inlined_parent_scope: None,
            local_data: ClearCrossCrate::Set(SourceScopeLocalData { lint_root }),
        });
        let mut builder = Builder {
            tcx,
            body: &mut *body,
            active,
            flag,
            mutant_scope,
        };
        // The block the check chain ends, and where both paths continue.
        let (chain, rest) = match store {
            Store::Statement(block, index) => {
                let data = &mut builder.body.basic_blocks.as_mut()[block];
                let after = data.statements.split_off(index + 1);
                let terminator = data.terminator.take();
                let rest = builder
                    .body
                    .basic_blocks
                    .as_mut()
                    .push(BasicBlockData::new_stmts(after, terminator, false));
                (block, rest)
            }
            Store::Call(block) => {
                let chain = builder
                    .body
                    .basic_blocks
                    .as_mut()
                    .push(BasicBlockData::new(None, false));
                let TerminatorKind::Call {
                    target: Some(target),
                    ..
                } = &mut builder.body.basic_blocks.as_mut()[block]
                    .terminator_mut()
                    .kind
                else {
                    unreachable!()
                };
                (chain, std::mem::replace(target, chain))
            }
        };
        let info = SourceInfo {
            scope: mutant_scope,
            ..source_info
        };
        let operand = Operand::Constant(Box::new(ConstOperand {
            span: info.span,
            user_ty: None,
            const_: value,
        }));
        let assign = StatementKind::Assign(Box::new((place, Rvalue::Use(operand, WithRetag::Yes))));
        let code = builder.block(
            vec![Statement::new(info, assign)],
            Terminator {
                attributes: Default::default(),
                source_info: info,
                kind: TerminatorKind::Goto { target: rest },
            },
        );
        let record = builder.record(mutants::encoding(name, "42", &location), source_info, code);
        let switch = builder.block(
            vec![],
            Terminator {
                attributes: Default::default(),
                source_info,
                kind: TerminatorKind::if_(Operand::Copy(Place::from(flag)), record, rest),
            },
        );
        let check = builder.check(&mutants::identifier(name, &location), source_info, switch);
        builder.body.basic_blocks.as_mut()[chain].terminator = Some(check);
    }
}

/// Records a mutant of `owner`'s body for `list_mutants`, continuing at
/// `target`.
pub(crate) fn record<'tcx>(
    encoding: &str,
    owner: DefId,
    source_info: SourceInfo,
    target: BasicBlock,
) -> Terminator<'tcx> {
    MUTANTS.lock().unwrap().insert(encoding.to_owned(), owner);
    Terminator {
        attributes: Default::default(),
        source_info,
        kind: TerminatorKind::Goto { target },
    }
}

/// Every mutant the driver built into the crate: its encoding and the body it
/// is in.
static MUTANTS: LazyLock<Mutex<BTreeMap<String, DefId>>> =
    LazyLock::new(|| Mutex::new(BTreeMap::new()));

/// The function a body belongs to, as `.mull_rust_functions` names it: a
/// closure is in the function that defines it.
fn function(tcx: TyCtxt<'_>, owner: DefId) -> String {
    rustc_middle::ty::print::with_no_trimmed_paths!(tcx.def_path_str(tcx.typeck_root_def_id(owner)))
}

/// Lists every mutant of the crate in `__mull_rust::active`, which any mutated
/// code the linker keeps calls. `mull-runner` therefore also sees the mutants
/// of code the binary does not contain, such as a generic function no one
/// instantiates. It reports them as not covered. The other bodies' MIR is
/// built first, which registers their mutants.
fn list_mutants<'tcx>(tcx: TyCtxt<'tcx>, body: &mut Body<'tcx>, active: LocalDefId) {
    for owner in tcx.hir_body_owners() {
        if owner != active && tcx.typeck_root_def_id_local(owner) != active && mutable(tcx, owner) {
            tcx.ensure_done()
                .mir_drops_elaborated_and_const_checked(owner);
        }
    }
    let mut mutants = MUTANTS.lock().unwrap().clone();
    mutants.extend(thir::REGISTRY.lock().unwrap().values().cloned());
    if mutants.is_empty() {
        return;
    }
    let blocks = body.basic_blocks.as_mut();
    let entry = blocks[START_BLOCK].clone();
    let source_info = entry.terminator().source_info;
    let moved = blocks.push(entry);
    let list = entries(tcx, &mutants, source_info, moved);
    blocks[START_BLOCK] = BasicBlockData::new(Some(list), false);
}

/// An inline assembly terminator adding each mutant's encoding to
/// `.mull_mutants` and `<identifier> in <function>` to `.mull_rust_functions`,
/// continuing at `target`.
fn entries<'tcx>(
    tcx: TyCtxt<'tcx>,
    mutants: &BTreeMap<String, DefId>,
    source_info: SourceInfo,
    target: BasicBlock,
) -> Terminator<'tcx> {
    fn section(entry: &mut String, name: &str, texts: impl IntoIterator<Item = String>) {
        use std::fmt::Write;
        entry.push_str(&format!(".pushsection {name},\"aR\"\n"));
        for text in texts {
            entry.push_str(".asciz \"");
            // Octal escapes, which every assembler reads, for the encoding's
            // separator and any other control character.
            for c in text.chars() {
                match c {
                    '\\' | '"' => entry.extend(['\\', c]),
                    c if c.is_ascii_control() => write!(entry, "\\{:03o}", u32::from(c)).unwrap(),
                    c => entry.push(c),
                }
            }
            entry.push_str("\"\n");
        }
        entry.push_str(".popsection\n");
    }
    let mut entry = String::new();
    section(&mut entry, ".mull_mutants", mutants.keys().cloned());
    let functions = mutants.iter().map(|(encoding, &owner)| {
        format!(
            "{} in {}",
            mutants::identifier_of(encoding),
            function(tcx, owner)
        )
    });
    section(&mut entry, ".mull_rust_functions", functions);
    Terminator {
        attributes: Default::default(),
        source_info,
        kind: TerminatorKind::InlineAsm {
            asm_macro: InlineAsmMacro::Asm,
            template: tcx
                .arena
                .alloc_from_iter([InlineAsmTemplatePiece::String(entry.into())]),
            operands: Box::new([]),
            options: InlineAsmOptions::NOMEM
                | InlineAsmOptions::NOSTACK
                | InlineAsmOptions::PRESERVES_FLAGS,
            line_spans: tcx.arena.alloc_from_iter([source_info.span]),
            targets: Box::new([target]),
            unwind: UnwindAction::Unreachable,
        },
    }
}

/// Functions and closures, except for code that can be evaluated at compile
/// time, whose MIR this query also provides, and code cargo-mutants skips.
pub(crate) fn mutable(tcx: TyCtxt<'_>, def: LocalDefId) -> bool {
    matches!(
        tcx.def_kind(def),
        DefKind::Fn | DefKind::AssocFn | DefKind::Closure
    ) && tcx.hir_body_const_context(def).is_none()
        && !skipped(tcx, def)
}

/// Whether `def` is in code that `cargo-mutants` skips along with everything
/// in it (a `#[test]` function, code under `#[cfg(test)]`, an `unsafe fn`, an
/// associated `fn new` or an `impl Default`) or in a naked function, whose body
/// may hold only inline assembly.
fn skipped(tcx: TyCtxt<'_>, def: LocalDefId) -> bool {
    let tests = test_functions(tcx);
    let default = tcx.get_diagnostic_item(rustc_span::sym::Default);
    let mut current = Some(tcx.typeck_root_def_id_local(def));
    while let Some(item) = current {
        if tests.contains(&item) {
            return true;
        }
        let attrs = tcx.hir_attrs(tcx.local_def_id_to_hir_id(item));
        let under_cfg_test = attrs.iter().any(|attr| match attr {
            hir::Attribute::Parsed(AttributeKind::CfgTrace(entries)) => {
                entries.iter().any(|(entry, _)| requires_test(entry))
            }
            _ => false,
        });
        if under_cfg_test {
            return true;
        }
        let skip = match tcx.def_kind(item) {
            DefKind::Fn | DefKind::AssocFn => {
                // As written: a safe `#[target_feature]` function's type is unsafe.
                let unsafe_fn = tcx.hir_node_by_def_id(item).fn_sig().is_some_and(|sig| {
                    matches!(
                        sig.header.safety,
                        hir::HeaderSafety::Normal(hir::Safety::Unsafe)
                    )
                });
                unsafe_fn
                    || tcx
                        .codegen_fn_attrs(item)
                        .flags
                        .contains(CodegenFnAttrFlags::NAKED)
                    || (tcx.def_kind(item) == DefKind::AssocFn
                        && tcx.item_name(item.to_def_id()) == rustc_span::sym::new)
            }
            DefKind::Impl { of_trait: true } => {
                default.is_some() && tcx.impl_opt_trait_id(item) == default
            }
            _ => false,
        };
        if skip {
            return true;
        }
        current = (item != CRATE_DEF_ID).then(|| tcx.local_parent(item));
    }
    false
}

fn requires_test(entry: &rustc_hir::attrs::CfgEntry) -> bool {
    use rustc_hir::attrs::CfgEntry;
    match entry {
        CfgEntry::NameValue {
            name, value: None, ..
        } => *name == rustc_span::sym::test,
        CfgEntry::All(entries, _) => entries.iter().any(requires_test),
        CfgEntry::Any(entries, _) => !entries.is_empty() && entries.iter().all(requires_test),
        _ => false,
    }
}

/// The `#[test]` functions. The test harness marks a constant of the same name
/// in the same module as each.
fn test_functions(tcx: TyCtxt<'_>) -> &'static HashSet<LocalDefId> {
    static TESTS: OnceLock<HashSet<LocalDefId>> = OnceLock::new();
    TESTS.get_or_init(|| {
        let mut markers: HashSet<(LocalDefId, Symbol)> = HashSet::new();
        let items = tcx.hir_crate_items(());
        for item in items.free_items() {
            let def = item.owner_id.def_id;
            let marked = tcx
                .hir_attrs(tcx.local_def_id_to_hir_id(def))
                .iter()
                .any(|attr| {
                    matches!(
                        attr,
                        hir::Attribute::Parsed(AttributeKind::RustcTestMarker(..))
                    )
                });
            if marked && matches!(tcx.def_kind(def), DefKind::Const { .. }) {
                markers.insert((tcx.local_parent(def), tcx.item_name(def.to_def_id())));
            }
        }
        items
            .free_items()
            .map(|item| item.owner_id.def_id)
            .filter(|&def| {
                tcx.def_kind(def) == DefKind::Fn
                    && markers.contains(&(tcx.local_parent(def), tcx.item_name(def.to_def_id())))
            })
            .collect()
    })
}

/// `crate::__mull_rust::active`, which `inject` added.
pub(crate) fn active_function(tcx: TyCtxt<'_>) -> Option<DefId> {
    static ACTIVE: OnceLock<Option<DefId>> = OnceLock::new();
    *ACTIVE.get_or_init(|| {
        tcx.hir_crate_items(())
            .free_items()
            .map(|item| item.owner_id.def_id)
            .find_map(|def| {
                let module = tcx.local_parent(def);
                (tcx.def_kind(def) == DefKind::Fn
                    && tcx.item_name(def.to_def_id()).as_str() == inject::FUNCTION
                    && module != CRATE_DEF_ID
                    && tcx.item_name(module.to_def_id()).as_str() == inject::MODULE
                    && tcx.local_parent(module) == CRATE_DEF_ID)
                    .then(|| def.to_def_id())
            })
    })
}

/// An operator the source wrote, keyed by the span of its expression.
#[derive(Clone)]
pub(crate) struct Site {
    pub(crate) kind: SiteKind,
    pub(crate) location: Location,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum SiteKind {
    Binary { op: BinOpKind, assign: bool },
    Unary(hir::UnOp),
}

pub(crate) fn sites(tcx: TyCtxt<'_>, def: LocalDefId) -> HashMap<Span, Site> {
    struct Collector<'tcx> {
        tcx: TyCtxt<'tcx>,
        sites: HashMap<Span, Site>,
    }

    impl<'tcx> Visitor<'tcx> for Collector<'tcx> {
        fn visit_expr(&mut self, expr: &'tcx hir::Expr<'tcx>) {
            let site = match expr.kind {
                hir::ExprKind::Binary(op, ..) => Some((
                    SiteKind::Binary {
                        op: op.node,
                        assign: false,
                    },
                    op.span,
                )),
                hir::ExprKind::AssignOp(op, ..) => Some((
                    SiteKind::Binary {
                        op: assigned(op.node),
                        assign: true,
                    },
                    op.span,
                )),
                hir::ExprKind::Unary(op @ (hir::UnOp::Neg | hir::UnOp::Not), operand) => {
                    unary_operator(self.tcx, expr.span, operand.span, op)
                        .map(|span| (SiteKind::Unary(op), span))
                }
                _ => None,
            };
            if let Some((kind, span)) = site
                && let Some(location) = location(self.tcx, span)
            {
                self.sites.insert(expr.span, Site { kind, location });
            }
            intravisit::walk_expr(self, expr);
            // MIR building stores an unchecked primitive operation straight
            // into an assigned place, with the span of the assignment.
            if let hir::ExprKind::Assign(_, value, _) = expr.kind
                && let Some(site) = self.sites.get(&value.span).cloned()
            {
                self.sites.entry(expr.span).or_insert(site);
            }
        }
    }

    let mut collector = Collector {
        tcx,
        sites: HashMap::new(),
    };
    if let Some(body) = tcx.hir_maybe_body_owned_by(def) {
        collector.visit_body(body);
    }
    collector.sites
}

/// The span of a unary operator: the last `!` or `-` before its operand. The
/// expression's span starts at parentheses around it, which HIR includes.
fn unary_operator(tcx: TyCtxt<'_>, expr: Span, operand: Span, op: hir::UnOp) -> Option<Span> {
    let character = if op == hir::UnOp::Neg { '-' } else { '!' };
    // An operand such as `matches!(..)` is located at the macro's call.
    let operand = operand.source_callsite();
    if operand.lo() < expr.lo() || operand.lo() > expr.hi() {
        return None;
    }
    let prefix = tcx
        .sess
        .source_map()
        .span_to_snippet(expr.with_hi(operand.lo()))
        .ok()?;
    let offset = prefix.rfind(character)?;
    let lo = expr.lo() + rustc_span::BytePos(offset as u32);
    Some(expr.with_lo(lo).with_hi(lo + rustc_span::BytePos(1)))
}

fn assigned(op: hir::AssignOpKind) -> BinOpKind {
    use hir::AssignOpKind::*;
    match op {
        AddAssign => BinOpKind::Add,
        SubAssign => BinOpKind::Sub,
        MulAssign => BinOpKind::Mul,
        DivAssign => BinOpKind::Div,
        RemAssign => BinOpKind::Rem,
        BitXorAssign => BinOpKind::BitXor,
        BitAndAssign => BinOpKind::BitAnd,
        BitOrAssign => BinOpKind::BitOr,
        ShlAssign => BinOpKind::Shl,
        ShrAssign => BinOpKind::Shr,
    }
}

/// The location of an operator the source wrote in a first-party file. Macros
/// produce operators with spans from their expansion, which are skipped, but
/// keep the spans of the tokens passed to them.
pub(crate) fn location(tcx: TyCtxt<'_>, span: Span) -> Option<Location> {
    if span.from_expansion() || span.is_dummy() {
        return None;
    }
    let source_map = tcx.sess.source_map();
    let begin = source_map.lookup_char_pos(span.lo());
    let end = source_map.lookup_char_pos(span.hi());
    let FileName::Real(name) = &begin.file.name else {
        return None;
    };
    let path = name.path(RemapPathScopeComponents::DEBUGINFO);
    if !crate::first_party(path) || !Path::new(path).extension().is_some_and(|ext| ext == "rs") {
        return None;
    }
    let column = |loc: &rustc_span::Loc, pos: rustc_span::BytePos| {
        let line_start = loc.file.line_bounds(loc.line - 1).start;
        (pos - line_start).0 as usize + 1
    };
    Some(Location {
        file: path.to_string_lossy().into_owned(),
        begin: (begin.line, column(&begin, span.lo())),
        end: (end.line, column(&end, span.hi())),
    })
}

fn rewrite<'tcx>(
    tcx: TyCtxt<'tcx>,
    body: &mut Body<'tcx>,
    active: DefId,
    sites: &HashMap<Span, Site>,
) {
    let lint_root = tcx.local_def_id_to_hir_id(tcx.local_parent(active.expect_local()));

    let mut targets = Vec::new();
    for (block, data) in body.basic_blocks.iter_enumerated() {
        if data.is_cleanup {
            continue;
        }
        for (index, statement) in data.statements.iter().enumerate() {
            let StatementKind::Assign(assign) = &statement.kind else {
                continue;
            };
            let Some(site) = sites.get(&statement.source_info.span) else {
                continue;
            };
            let mutants: Vec<Mutant<'tcx>> = match (&assign.1, site.kind) {
                (Rvalue::BinaryOp(op, operands), SiteKind::Binary { op: source, assign })
                    if mutants::computes(*op, source) =>
                {
                    let ty = operands.0.ty(&body.local_decls, tcx);
                    mutants::mutators(source, assign, Some(ty))
                        .iter()
                        .map(|mutator| Mutant {
                            name: mutator.name,
                            replacement: mutator.replacement,
                            kind: MutantKind::Operator {
                                computation: mutants::computation(*op, mutator),
                                division_checks: mutants::needs_division_checks(*op, mutator, ty),
                                ty,
                            },
                        })
                        .collect()
                }
                (Rvalue::UnaryOp(op, operand), SiteKind::Unary(source))
                    if matches!(
                        (op, source),
                        (UnOp::Neg, hir::UnOp::Neg) | (UnOp::Not, hir::UnOp::Not)
                    ) =>
                {
                    let ty = operand.ty(&body.local_decls, tcx);
                    mutants::unary_mutator(source, Some(ty))
                        .map(|name| Mutant {
                            name,
                            replacement: "",
                            kind: MutantKind::Identity(operand.clone()),
                        })
                        .into_iter()
                        .collect()
                }
                _ => continue,
            };
            if !mutants.is_empty() {
                targets.push((block, index, mutants, &site.location));
            }
        }
    }
    let typing_env = TypingEnv::non_body_analysis(tcx, body.source.def_id());
    let mut calls = Vec::new();
    for (block, data) in body.basic_blocks.iter_enumerated() {
        let Some(Terminator {
            kind:
                TerminatorKind::Call {
                    func,
                    destination,
                    call_source: CallSource::OverloadedOperator,
                    fn_span,
                    ..
                },
            ..
        }) = &data.terminator
        else {
            continue;
        };
        if data.is_cleanup {
            continue;
        }
        let Some(site) = sites.get(fn_span) else {
            continue;
        };
        let Some((method, args)) = func.const_fn_def() else {
            continue;
        };
        let output = destination.ty(&body.local_decls, tcx).ty;
        let mutants: Vec<Mutant<'tcx>> = match site.kind {
            SiteKind::Binary { op, assign } => {
                if mutants::mir_op(op).and_then(|op| operator_method(tcx, op, assign))
                    != Some(method)
                {
                    continue;
                }
                mutants::mutators(op, assign, None)
                    .iter()
                    .filter_map(|mutator| {
                        let replacement = operator_method(tcx, mutator.op, assign)?;
                        applies(tcx, typing_env, replacement, args, output).then(|| Mutant {
                            name: mutator.name,
                            replacement: mutator.replacement,
                            kind: MutantKind::Call(Operand::function_handle(
                                tcx,
                                replacement,
                                args,
                                *fn_span,
                            )),
                        })
                    })
                    .collect()
            }
            SiteKind::Unary(op) => {
                let items = tcx.lang_items();
                let trait_def = match op {
                    hir::UnOp::Neg => items.neg_trait(),
                    hir::UnOp::Not => items.not_trait(),
                    hir::UnOp::Deref => None,
                };
                let TerminatorKind::Call { args: operands, .. } = &data.terminator().kind else {
                    unreachable!()
                };
                let [operand] = &operands[..] else { continue };
                // Deleting the operator leaves its operand, if that has the
                // operator's output type.
                if trait_def.is_none_or(|trait_def| tcx.trait_of_assoc(method) != Some(trait_def))
                    || operand.node.ty(&body.local_decls, tcx) != output
                {
                    continue;
                }
                mutants::unary_mutator(op, None)
                    .map(|name| Mutant {
                        name,
                        replacement: "",
                        kind: MutantKind::Identity(operand.node.clone()),
                    })
                    .into_iter()
                    .collect()
            }
        };
        if !mutants.is_empty() {
            calls.push((block, mutants, &site.location));
        }
    }
    if targets.is_empty() && calls.is_empty() {
        return;
    }

    let flag = body
        .local_decls
        .push(LocalDecl::new(tcx.types.bool, body.span));
    // Later statements first, so that splitting a block leaves the indices of
    // the earlier ones valid.
    targets.sort_by_key(|target| Reverse((target.0, target.1)));
    let scope_for = |body: &mut Body<'tcx>, scope: SourceScope| {
        body.source_scopes.push(SourceScopeData {
            span: body.source_scopes[scope].span,
            parent_scope: Some(scope),
            inlined: None,
            inlined_parent_scope: None,
            local_data: ClearCrossCrate::Set(SourceScopeLocalData { lint_root }),
        })
    };
    // A call ends its block, so mutating it moves no statements: do the calls
    // first, then the statements, last first.
    for (block, mutants, location) in calls {
        let scope = body.basic_blocks[block].terminator().source_info.scope;
        let mutant_scope = scope_for(body, scope);
        let mut builder = Builder {
            tcx,
            body: &mut *body,
            active,
            flag,
            mutant_scope,
        };
        builder.split_call(block, &mutants, location);
    }
    for (block, index, mutants, location) in targets {
        let scope = body.basic_blocks[block].statements[index].source_info.scope;
        let mutant_scope = scope_for(body, scope);
        let mut builder = Builder {
            tcx,
            body: &mut *body,
            active,
            flag,
            mutant_scope,
        };
        builder.split(block, index, &mutants, location);
    }
}

/// The trait method computing `op`, or `op=` when `assign` is set.
fn operator_method(tcx: TyCtxt<'_>, op: BinOp, assign: bool) -> Option<DefId> {
    let items = tcx.lang_items();
    let (trait_def, name) = match (op, assign) {
        (BinOp::Eq, false) => (items.eq_trait()?, "eq"),
        (BinOp::Ne, false) => (items.eq_trait()?, "ne"),
        (BinOp::Lt, false) => (items.partial_ord_trait()?, "lt"),
        (BinOp::Le, false) => (items.partial_ord_trait()?, "le"),
        (BinOp::Gt, false) => (items.partial_ord_trait()?, "gt"),
        (BinOp::Ge, false) => (items.partial_ord_trait()?, "ge"),
        (BinOp::Add, false) => (items.add_trait()?, "add"),
        (BinOp::Sub, false) => (items.sub_trait()?, "sub"),
        (BinOp::Mul, false) => (items.mul_trait()?, "mul"),
        (BinOp::Div, false) => (items.div_trait()?, "div"),
        (BinOp::Rem, false) => (items.rem_trait()?, "rem"),
        (BinOp::BitAnd, false) => (items.bitand_trait()?, "bitand"),
        (BinOp::BitOr, false) => (items.bitor_trait()?, "bitor"),
        (BinOp::BitXor, false) => (items.bitxor_trait()?, "bitxor"),
        (BinOp::Shl, false) => (items.shl_trait()?, "shl"),
        (BinOp::Shr, false) => (items.shr_trait()?, "shr"),
        (BinOp::Add, true) => (items.add_assign_trait()?, "add_assign"),
        (BinOp::Sub, true) => (items.sub_assign_trait()?, "sub_assign"),
        (BinOp::Mul, true) => (items.mul_assign_trait()?, "mul_assign"),
        (BinOp::Div, true) => (items.div_assign_trait()?, "div_assign"),
        (BinOp::Rem, true) => (items.rem_assign_trait()?, "rem_assign"),
        (BinOp::BitAnd, true) => (items.bitand_assign_trait()?, "bitand_assign"),
        (BinOp::BitOr, true) => (items.bitor_assign_trait()?, "bitor_assign"),
        (BinOp::BitXor, true) => (items.bitxor_assign_trait()?, "bitxor_assign"),
        (BinOp::Shl, true) => (items.shl_assign_trait()?, "shl_assign"),
        (BinOp::Shr, true) => (items.shr_assign_trait()?, "shr_assign"),
        _ => return None,
    };
    tcx.associated_items(trait_def)
        .filter_by_name_unhygienic(Symbol::intern(name))
        .find(|item| matches!(item.kind, AssocKind::Fn { .. }))
        .map(|item| item.def_id)
}

/// Whether `method`'s trait holds for `args` and the method returns `output`,
/// so that the call can replace one returning `output`.
fn applies<'tcx>(
    tcx: TyCtxt<'tcx>,
    typing_env: TypingEnv<'tcx>,
    method: DefId,
    args: GenericArgsRef<'tcx>,
    output: Ty<'tcx>,
) -> bool {
    let Some(trait_def) = tcx.trait_of_assoc(method) else {
        return false;
    };
    let (infcx, param_env) = tcx.infer_ctxt().build_with_typing_env(typing_env);
    let trait_ref = TraitRef::new(tcx, trait_def, args);
    let obligation = Obligation::new(tcx, ObligationCause::dummy(), param_env, trait_ref);
    if !infcx.predicate_must_hold_modulo_regions(&obligation) {
        return false;
    }
    let returns = tcx.fn_sig(method).instantiate(tcx, args).map(|signature| {
        tcx.instantiate_bound_regions_with_erased(signature)
            .output()
    });
    match tcx.try_normalize_erasing_regions(typing_env, returns) {
        Ok(returns) => returns == tcx.erase_and_anonymize_regions(output),
        Err(_) => false,
    }
}

/// A replacement for one operator.
struct Mutant<'tcx> {
    name: &'static str,
    /// The source text the mutant has in place of the operator.
    replacement: &'static str,
    kind: MutantKind<'tcx>,
}

enum MutantKind<'tcx> {
    /// A primitive operator statement's replacement.
    Operator {
        computation: Computation,
        division_checks: bool,
        ty: Ty<'tcx>,
    },
    /// An overloaded operator call's: the trait method to call instead.
    Call(Operand<'tcx>),
    /// A unary operator's, primitive or overloaded: its operand.
    Identity(Operand<'tcx>),
}

struct Builder<'a, 'tcx> {
    tcx: TyCtxt<'tcx>,
    body: &'a mut Body<'tcx>,
    active: DefId,
    flag: Local,
    /// Mutant code's scope, which takes the runtime module's lint levels.
    mutant_scope: SourceScope,
}

impl<'tcx> Builder<'_, 'tcx> {
    fn block(
        &mut self,
        statements: Vec<Statement<'tcx>>,
        terminator: Terminator<'tcx>,
    ) -> BasicBlock {
        self.body
            .basic_blocks
            .as_mut()
            .push(BasicBlockData::new_stmts(
                statements,
                Some(terminator),
                false,
            ))
    }

    fn temporary(&mut self, ty: Ty<'tcx>, span: Span) -> Local {
        self.body.local_decls.push(LocalDecl::new(ty, span))
    }

    fn constant(&self, ty: Ty<'tcx>, value: Scalar, span: Span) -> Operand<'tcx> {
        Operand::const_from_scalar(self.tcx, ty, value, span)
    }

    /// Splits the statement at `index` of `block` into a chain of checks that
    /// select one of `mutants` or the original, all continuing after it.
    fn split(
        &mut self,
        block: BasicBlock,
        index: usize,
        mutants: &[Mutant<'tcx>],
        location: &Location,
    ) {
        let data = &mut self.body.basic_blocks.as_mut()[block];
        let after = data.statements.split_off(index + 1);
        let original = data.statements.pop().expect("the statement to mutate");
        let terminator = data.terminator.take();
        let source_info = original.source_info;
        let rest = self
            .body
            .basic_blocks
            .as_mut()
            .push(BasicBlockData::new_stmts(after, terminator, false));

        let StatementKind::Assign(assign) = &original.kind else {
            unreachable!()
        };
        let place = assign.0;
        let operands = match &assign.1 {
            Rvalue::BinaryOp(_, operands) => Some((**operands).clone()),
            _ => None,
        };
        let goto_rest = Terminator {
            attributes: Default::default(),
            source_info,
            kind: TerminatorKind::Goto { target: rest },
        };

        // Built from the last mutant back, so that each check can fall through
        // to the next and the last to the original statement.
        let mut otherwise = self.block(vec![original], goto_rest);
        for (position, mutant) in mutants.iter().enumerate().rev() {
            let code = self.mutant_code(place, operands.as_ref(), mutant, source_info, rest);
            let encoding = mutants::encoding(mutant.name, mutant.replacement, location);
            let record = self.record(encoding, source_info, code);
            let switch = self.block(
                vec![],
                Terminator {
                    attributes: Default::default(),
                    source_info,
                    kind: TerminatorKind::if_(
                        Operand::Copy(Place::from(self.flag)),
                        record,
                        otherwise,
                    ),
                },
            );
            let id = mutants::identifier(mutant.name, location);
            let check = self.check(&id, source_info, switch);
            if position == 0 {
                self.body.basic_blocks.as_mut()[block].terminator = Some(check);
            } else {
                otherwise = self.block(vec![], check);
            }
        }
    }

    /// Replaces the call ending `block` with a chain of checks selecting a
    /// call of one of `mutants`' methods or the original.
    fn split_call(&mut self, block: BasicBlock, mutants: &[Mutant<'tcx>], location: &Location) {
        let original = self.body.basic_blocks.as_mut()[block]
            .terminator
            .take()
            .expect("the call");
        let source_info = original.source_info;
        let mut otherwise = self.block(vec![], original.clone());
        for (position, mutant) in mutants.iter().enumerate().rev() {
            let mut call = original.clone();
            call.source_info.scope = self.mutant_scope;
            let TerminatorKind::Call {
                func,
                destination,
                target,
                ..
            } = &mut call.kind
            else {
                unreachable!()
            };
            let code = match &mutant.kind {
                MutantKind::Call(method) => {
                    *func = method.clone();
                    self.block(vec![], call)
                }
                MutantKind::Identity(operand) => {
                    let info = call.source_info;
                    let assign = StatementKind::Assign(Box::new((
                        *destination,
                        Rvalue::Use(operand.clone(), WithRetag::Yes),
                    )));
                    let target = target.expect("an operator call returns");
                    self.block(
                        vec![Statement::new(info, assign)],
                        Terminator {
                            attributes: Default::default(),
                            source_info: info,
                            kind: TerminatorKind::Goto { target },
                        },
                    )
                }
                MutantKind::Operator { .. } => unreachable!(),
            };
            let encoding = mutants::encoding(mutant.name, mutant.replacement, location);
            let record = self.record(encoding, source_info, code);
            let switch = self.block(
                vec![],
                Terminator {
                    attributes: Default::default(),
                    source_info,
                    kind: TerminatorKind::if_(
                        Operand::Copy(Place::from(self.flag)),
                        record,
                        otherwise,
                    ),
                },
            );
            let check = self.check(
                &mutants::identifier(mutant.name, location),
                source_info,
                switch,
            );
            if position == 0 {
                self.body.basic_blocks.as_mut()[block].terminator = Some(check);
            } else {
                otherwise = self.block(vec![], check);
            }
        }
    }

    /// `flag = __mull_rust::active(hash(id))`, continuing at `target`.
    fn check(&self, id: &str, source_info: SourceInfo, target: BasicBlock) -> Terminator<'tcx> {
        let span = source_info.span;
        Terminator {
            attributes: Default::default(),
            source_info,
            kind: TerminatorKind::Call {
                func: Operand::function_handle(self.tcx, self.active, &[], span),
                args: Box::new([Spanned {
                    node: self.constant(
                        self.tcx.types.u64,
                        Scalar::from_u64(mutants::hash(id)),
                        span,
                    ),
                    span,
                }]),
                destination: Place::from(self.flag),
                target: Some(target),
                // The runtime does not unwind; if it did, the process aborts.
                unwind: UnwindAction::Terminate(UnwindTerminateReason::Abi),
                call_source: CallSource::Misc,
                fn_span: span,
            },
        }
    }

    /// A block recording a mutant, continuing at `target`.
    fn record(
        &mut self,
        encoding: String,
        source_info: SourceInfo,
        target: BasicBlock,
    ) -> BasicBlock {
        let terminator = record(&encoding, self.body.source.def_id(), source_info, target);
        self.block(vec![], terminator)
    }

    /// The blocks computing `mutant` into `place`, continuing at `rest`.
    fn mutant_code(
        &mut self,
        place: Place<'tcx>,
        operands: Option<&(Operand<'tcx>, Operand<'tcx>)>,
        mutant: &Mutant<'tcx>,
        source_info: SourceInfo,
        rest: BasicBlock,
    ) -> BasicBlock {
        let info = SourceInfo {
            scope: self.mutant_scope,
            ..source_info
        };
        let goto_rest = Terminator {
            attributes: Default::default(),
            source_info: info,
            kind: TerminatorKind::Goto { target: rest },
        };
        let (computation, division_checks, ty) = match &mutant.kind {
            MutantKind::Operator {
                computation,
                division_checks,
                ty,
            } => (*computation, *division_checks, *ty),
            MutantKind::Identity(operand) => {
                let statement = StatementKind::Assign(Box::new((
                    place,
                    Rvalue::Use(operand.clone(), WithRetag::Yes),
                )));
                return self.block(vec![Statement::new(info, statement)], goto_rest);
            }
            MutantKind::Call(_) => unreachable!(),
        };
        let operands = operands.expect("a binary operator's operands");
        let span = info.span;
        let op = computation.op();
        let rvalue = Rvalue::BinaryOp(op, Box::new(operands.clone()));
        let statements = match computation {
            Computation::Plain(_) | Computation::Checked(_) => {
                vec![Statement::new(
                    info,
                    StatementKind::Assign(Box::new((place, rvalue))),
                )]
            }
            Computation::Unchecked(_) => {
                let value = self.temporary(ty, span);
                let pair = Rvalue::Aggregate(
                    Box::new(AggregateKind::Tuple),
                    [
                        Operand::Move(Place::from(value)),
                        Operand::Constant(Box::new(ConstOperand {
                            span,
                            user_ty: None,
                            const_: Const::from_bool(self.tcx, false),
                        })),
                    ]
                    .into_iter()
                    .collect(),
                );
                vec![
                    Statement::new(
                        info,
                        StatementKind::Assign(Box::new((Place::from(value), rvalue))),
                    ),
                    Statement::new(info, StatementKind::Assign(Box::new((place, pair)))),
                ]
            }
        };
        let mut next = self.block(statements, goto_rest);
        if division_checks {
            next = self.division_checks(op, operands, ty, info, next);
        }
        next
    }

    /// The checks MIR building emits before an integer division by `rhs`: a
    /// zero divisor, and for signed types `MIN / -1`, panic as the division
    /// would.
    fn division_checks(
        &mut self,
        op: BinOp,
        (lhs, rhs): &(Operand<'tcx>, Operand<'tcx>),
        ty: Ty<'tcx>,
        info: SourceInfo,
        target: BasicBlock,
    ) -> BasicBlock {
        let span = info.span;
        let bool_ty = self.tcx.types.bool;
        let (size, signed) = ty.int_size_and_signed(self.tcx);
        let assign = |place: Local, rvalue: Rvalue<'tcx>| {
            Statement::new(
                info,
                StatementKind::Assign(Box::new((Place::from(place), rvalue))),
            )
        };
        let assert = |cond: Local, msg: AssertKind<Operand<'tcx>>, target: BasicBlock| Terminator {
            attributes: Default::default(),
            source_info: info,
            kind: TerminatorKind::Assert {
                cond: Operand::Move(Place::from(cond)),
                expected: false,
                msg: Box::new(msg),
                target,
                // The statement has no unwind edge to the frame's drops. A panic
                // here aborts rather than skip them.
                unwind: UnwindAction::Terminate(UnwindTerminateReason::Abi),
            },
        };

        let mut next = target;
        if signed {
            let minus_one = self.temporary(bool_ty, span);
            let minimum = self.temporary(bool_ty, span);
            let overflow = self.temporary(bool_ty, span);
            let statements = vec![
                assign(
                    minus_one,
                    Rvalue::BinaryOp(
                        BinOp::Eq,
                        Box::new((
                            rhs.to_copy(),
                            self.constant(ty, Scalar::from_int(-1, size), span),
                        )),
                    ),
                ),
                assign(
                    minimum,
                    Rvalue::BinaryOp(
                        BinOp::Eq,
                        Box::new((
                            lhs.to_copy(),
                            self.constant(ty, Scalar::from_int(size.signed_int_min(), size), span),
                        )),
                    ),
                ),
                assign(
                    overflow,
                    Rvalue::BinaryOp(
                        BinOp::BitAnd,
                        Box::new((
                            Operand::Move(Place::from(minus_one)),
                            Operand::Move(Place::from(minimum)),
                        )),
                    ),
                ),
            ];
            let msg = AssertKind::Overflow(op, lhs.to_copy(), rhs.to_copy());
            next = self.block(statements, assert(overflow, msg, next));
        }
        let zero = self.temporary(bool_ty, span);
        let statement = assign(
            zero,
            Rvalue::BinaryOp(
                BinOp::Eq,
                Box::new((
                    rhs.to_copy(),
                    self.constant(ty, Scalar::from_uint(0u8, size), span),
                )),
            ),
        );
        let msg = match op {
            BinOp::Rem => AssertKind::RemainderByZero(lhs.to_copy()),
            _ => AssertKind::DivisionByZero(lhs.to_copy()),
        };
        self.block(vec![statement], assert(zero, msg, next))
    }
}
