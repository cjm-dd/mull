//! Mutants of source structure that MIR building lowers away.
//!
//! The driver overrides `thir_body` and rewrites `&&`, `||`, conditions, `!` on
//! `bool`, match guards and match arms. Each rewrite combines the original
//! expression with `m = __mull_rust::active(hash)` through `^`, `!`, `&&`
//! and `||`. It therefore adds no scopes, evaluates each original operand at
//! most once and leaves drops to MIR building. New nodes have no span. Coverage
//! instrumentation therefore gives them no regions. They take the temporary
//! scope of the expression they wrap, which MIR building has entered when it
//! evaluates them.
//!
//! `list_mutants` in `mutate.rs` lists the mutants in `REGISTRY` with the
//! others.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, OnceLock};

use rustc_data_structures::steal::Steal;
use rustc_hir::def_id::{DefId, LocalDefId};
use rustc_hir::{self as hir, BinOpKind, ItemLocalId, MatchSource};
use rustc_middle::mir::{BinOp, UnOp};
use rustc_middle::thir::{ArmId, Expr, ExprId, ExprKind, LogicalOp, PatKind, Thir};
use rustc_middle::ty::{Binder, GenericArg, ScalarInt, Ty, TyCtxt};
use rustc_middle::util::Providers;
use rustc_span::{DesugaringKind, ErrorGuaranteed, Span, DUMMY_SP};

use crate::mutants::{self, Location};
use crate::mutate::{self, Site, SiteKind};

type ThirProvider = for<'tcx> fn(
    TyCtxt<'tcx>,
    LocalDefId,
) -> Result<(&'tcx Steal<Thir<'tcx>>, ExprId), ErrorGuaranteed>;

static DEFAULT_PROVIDER: OnceLock<ThirProvider> = OnceLock::new();

/// The encodings of THIR mutants and the bodies they are in, by the hash their
/// switch passes to `active`.
pub(crate) static REGISTRY: LazyLock<Mutex<HashMap<u64, (String, DefId)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(crate) fn override_queries(providers: &mut Providers) {
    let _ = DEFAULT_PROVIDER.set(providers.queries.thir_body);
    providers.queries.thir_body = thir_body;
}

fn thir_body(
    tcx: TyCtxt<'_>,
    def: LocalDefId,
) -> Result<(&Steal<Thir<'_>>, ExprId), ErrorGuaranteed> {
    let default = DEFAULT_PROVIDER
        .get()
        .expect("the default provider is saved first");
    let (thir, root) = default(tcx, def)?;
    if !mutate::enabled() || !mutate::mutable(tcx, def) {
        return Ok((thir, root));
    }
    let Some(active) = mutate::active_function(tcx) else {
        return Ok((thir, root));
    };
    let sites = mutate::sites(tcx, def);
    let mut thir = thir.steal();
    Rewriter {
        tcx,
        thir: &mut thir,
        owner: def.to_def_id(),
        active,
        sites: &sites,
    }
    .rewrite();
    Ok((tcx.alloc_steal_thir(thir), root))
}

struct Rewriter<'a, 'tcx> {
    tcx: TyCtxt<'tcx>,
    thir: &'a mut Thir<'tcx>,
    owner: DefId,
    active: DefId,
    sites: &'a HashMap<Span, Site>,
}

impl<'tcx> Rewriter<'_, 'tcx> {
    fn rewrite(&mut self) {
        // Only the original expressions; rewrites add more.
        let count = self.thir.exprs.len();
        for index in 0..count {
            let id = ExprId::from_usize(index);
            match self.thir.exprs[id].kind {
                ExprKind::LogicalOp { op, lhs, rhs } => self.logical(id, op, lhs, rhs),
                ExprKind::If { cond, .. } => self.condition(self.thir.exprs[id].span, cond),
                ExprKind::Unary { op: UnOp::Not, .. } if self.thir.exprs[id].ty.is_bool() => {
                    self.negation(id)
                }
                ExprKind::Match {
                    scrutinee,
                    ref arms,
                    match_source: MatchSource::Normal,
                } => {
                    let arms = arms.clone();
                    self.arms(scrutinee, &arms)
                }
                _ => {}
            }
        }
    }

    /// `a && b` becomes `m ^ ((m ^ a) && (m ^ b))`, which is `a || b` when `m`
    /// is set, and `||` likewise.
    fn logical(&mut self, id: ExprId, op: LogicalOp, lhs: ExprId, rhs: ExprId) {
        let span = self.thir.exprs[id].span;
        let Some(site) = self.sites.get(&span) else {
            return;
        };
        let (name, replacement) = match (op, site.kind) {
            (
                LogicalOp::And,
                SiteKind::Binary {
                    op: BinOpKind::And, ..
                },
            ) => ("rust_logical_and_to_or", "||"),
            (
                LogicalOp::Or,
                SiteKind::Binary {
                    op: BinOpKind::Or, ..
                },
            ) => ("rust_logical_or_to_and", "&&"),
            _ => return,
        };
        if self.contains_let(lhs) || self.contains_let(rhs) {
            return;
        }
        let scope = self.thir.exprs[id].temp_scope_id;
        let hash = self.register(name, replacement, &site.location);
        let lhs = self.xor_switch(hash, lhs, scope);
        let rhs = self.xor_switch(hash, rhs, scope);
        let inner = self.push(ExprKind::LogicalOp { op, lhs, rhs }, scope);
        let outer = self.xor(hash, inner, scope);
        self.thir.exprs[id] = outer;
    }

    /// A condition `c` becomes `m ^ c`, as Mull's `negate_mutator` negates it.
    fn condition(&mut self, span: Span, cond: ExprId) {
        if self.contains_let(cond) {
            return;
        }
        let Some(location) = self.written(span, self.thir.exprs[cond].span) else {
            return;
        };
        let hash = self.register("rust_negate_condition", "!(...)", &location);
        self.wrap(cond, hash);
    }

    /// `!x` becomes `m ^ !x`, which is `x` when `m` is set.
    fn negation(&mut self, id: ExprId) {
        let Some(site) = self.sites.get(&self.thir.exprs[id].span) else {
            return;
        };
        if site.kind != SiteKind::Unary(hir::UnOp::Not) {
            return;
        }
        let hash = self.register("rust_remove_negation", "", &site.location);
        self.wrap(id, hash);
    }

    /// A guard `g` becomes `!mf && (mt || g)`, where `mt` forces it true and
    /// `mf` false. An active switch skips `g`, as its constant would. Unmutated,
    /// the guard calls both switches before `g`. The trace therefore records
    /// both. When an unguarded `_` arm exists, an arm without a guard gets the
    /// guard `!m`, which deletes it.
    fn arms(&mut self, scrutinee: ExprId, arms: &[ArmId]) {
        let catch_all = arms.iter().any(|&arm| {
            let arm = &self.thir.arms[arm];
            matches!(arm.pattern.kind, PatKind::Wild) && arm.guard.is_none()
        });
        let scrutinee_scope = self.thir.exprs[scrutinee].temp_scope_id;
        for &arm in arms {
            match self.thir.arms[arm].guard {
                Some(guard) => {
                    if self.contains_let(guard) {
                        continue;
                    }
                    let arm_span = self.thir.arms[arm].span;
                    let Some(location) = self.written(arm_span, self.thir.exprs[guard].span) else {
                        continue;
                    };
                    let scope = self.thir.exprs[guard].temp_scope_id;
                    let to_true = self.register("rust_match_guard_to_true", "true", &location);
                    let to_false = self.register("rust_match_guard_to_false", "false", &location);
                    let unset = self.switch(to_false, scope);
                    let not = self.push(
                        ExprKind::Unary {
                            op: UnOp::Not,
                            arg: unset,
                        },
                        scope,
                    );
                    let set = self.switch(to_true, scope);
                    let or = self.push(
                        ExprKind::LogicalOp {
                            op: LogicalOp::Or,
                            lhs: set,
                            rhs: guard,
                        },
                        scope,
                    );
                    let new = self.push(
                        ExprKind::LogicalOp {
                            op: LogicalOp::And,
                            lhs: not,
                            rhs: or,
                        },
                        scope,
                    );
                    self.thir.arms[arm].guard = Some(new);
                }
                None => {
                    if !catch_all || matches!(self.thir.arms[arm].pattern.kind, PatKind::Wild) {
                        continue;
                    }
                    let Some(location) = mutate::location(self.tcx, self.thir.arms[arm].span)
                    else {
                        continue;
                    };
                    let hash = self.register("rust_delete_match_arm", "", &location);
                    let set = self.switch(hash, scrutinee_scope);
                    let guard = self.push(
                        ExprKind::Unary {
                            op: UnOp::Not,
                            arg: set,
                        },
                        scrutinee_scope,
                    );
                    self.thir.arms[arm].guard = Some(guard);
                }
            }
        }
    }

    /// The location of `part` of an expression at `whole` that the source
    /// wrote. A macro call there, such as a guard `matches!(..)`, is located at
    /// the call; a part of a macro's own expansion has none.
    fn written(&self, whole: Span, part: Span) -> Option<Location> {
        // The `if` of a `while` loop is a desugaring of the loop.
        let whole = if whole.is_desugaring(DesugaringKind::WhileLoop) {
            whole.parent_callsite().unwrap_or(whole)
        } else {
            whole
        };
        if whole.from_expansion() {
            return None;
        }
        let part = if part.from_expansion() {
            part.source_callsite()
        } else {
            part
        };
        mutate::location(self.tcx, part)
    }

    /// Records a mutant's encoding and returns the hash of its identifier.
    fn register(&mut self, name: &str, replacement: &str, location: &Location) -> u64 {
        let hash = mutants::hash(&mutants::identifier(name, location));
        REGISTRY.lock().unwrap().insert(
            hash,
            (mutants::encoding(name, replacement, location), self.owner),
        );
        hash
    }

    /// Replaces the boolean expression at `id` with `m ^ <it>`.
    fn wrap(&mut self, id: ExprId, hash: u64) {
        let original = self.thir.exprs[id].clone();
        let scope = original.temp_scope_id;
        let moved = self.thir.exprs.push(original);
        self.thir.exprs[id] = self.xor(hash, moved, scope);
    }

    /// `m ^ <operand>`, pushed.
    fn xor_switch(&mut self, hash: u64, operand: ExprId, scope: ItemLocalId) -> ExprId {
        let xor = self.xor(hash, operand, scope);
        self.thir.exprs.push(xor)
    }

    /// `m ^ <operand>`.
    fn xor(&mut self, hash: u64, operand: ExprId, scope: ItemLocalId) -> Expr<'tcx> {
        let switch = self.switch(hash, scope);
        self.expr(
            ExprKind::Binary {
                op: BinOp::BitXor,
                lhs: switch,
                rhs: operand,
            },
            self.tcx.types.bool,
            scope,
        )
    }

    /// `__mull_rust::active(hash)`.
    fn switch(&mut self, hash: u64, scope: ItemLocalId) -> ExprId {
        let function = Ty::new_fn_def(
            self.tcx,
            self.active,
            Binder::dummy([] as [GenericArg<'tcx>; 0]),
        );
        let fun = self.thir.exprs.push(self.expr(
            ExprKind::ZstLiteral { user_ty: None },
            function,
            scope,
        ));
        let arg = self.thir.exprs.push(self.expr(
            ExprKind::NonHirLiteral {
                lit: ScalarInt::from(hash),
                user_ty: None,
            },
            self.tcx.types.u64,
            scope,
        ));
        let call = ExprKind::Call {
            ty: function,
            fun,
            args: Box::new([arg]),
            from_hir_call: true,
            fn_span: DUMMY_SP,
        };
        self.push(call, scope)
    }

    /// A new boolean expression.
    fn push(&mut self, kind: ExprKind<'tcx>, scope: ItemLocalId) -> ExprId {
        let expr = self.expr(kind, self.tcx.types.bool, scope);
        self.thir.exprs.push(expr)
    }

    fn expr(&self, kind: ExprKind<'tcx>, ty: Ty<'tcx>, temp_scope_id: ItemLocalId) -> Expr<'tcx> {
        Expr {
            kind,
            ty,
            temp_scope_id,
            span: DUMMY_SP,
        }
    }

    /// Whether `id` binds with `let`, as in a let chain, which `^` and the
    /// guard's `||` cannot take.
    fn contains_let(&self, id: ExprId) -> bool {
        match self.thir.exprs[id].kind {
            ExprKind::Let { .. } => true,
            ExprKind::LogicalOp { lhs, rhs, .. } => {
                self.contains_let(lhs) || self.contains_let(rhs)
            }
            ExprKind::Scope { value, .. } => self.contains_let(value),
            ExprKind::Use { source } => self.contains_let(source),
            _ => false,
        }
    }
}
