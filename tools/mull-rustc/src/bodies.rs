//! Mutants replacing a function's body with a value of its return type, as
//! `cargo-mutants`' `FnValue` mutants do.
//!
//! The driver overrides `mir_promoted`, which runs after coverage
//! instrumentation and before borrow checking, drop elaboration and the
//! coroutine transform. Ahead of the body's entry it checks each value's
//! switch. A set switch writes the value to the return place, drops the
//! arguments and returns. Drop elaboration treats those drops like any other.
//! An `async fn` is mutated in its coroutine, whose return place still holds
//! the output before the coroutine transform.
//!
//! A value is a constant or an aggregate such as `Some(v)` or `[v; N]`. It can
//! also be a call of `Default::default`, `From::from` or
//! `FromIterator::from_iter`. A reference is a leaked `Vec` or `Box`,
//! reborrowed when shared. A trait's
//! method is called only when trait selection says it applies. Every mutant
//! therefore type-checks.

use std::sync::OnceLock;

use rustc_apfloat::ieee::{Double, Single};
use rustc_apfloat::Float;
use rustc_data_structures::steal::Steal;
use rustc_hir::def::DefKind;
use rustc_hir::def_id::{DefId, LocalDefId};
use rustc_hir::{self as hir, CoroutineDesugaring, CoroutineKind, CoroutineSource};
use rustc_index::IndexVec;
use rustc_infer::infer::TyCtxtInferExt;
use rustc_infer::traits::{Obligation, ObligationCause};
use rustc_middle::mir::interpret::Scalar;
use rustc_middle::mir::{
    AggregateKind, BasicBlock, BasicBlockData, Body, BorrowKind, CallSource, ClearCrossCrate,
    Const, ConstOperand, ConstValue, LocalDecl, Operand, Place, Promoted, Rvalue, SourceInfo,
    SourceScopeData, SourceScopeLocalData, Statement, StatementKind, Terminator, TerminatorKind,
    UnwindAction, UnwindTerminateReason, WithRetag, OUTERMOST_SOURCE_SCOPE, RETURN_PLACE,
    START_BLOCK,
};
use rustc_middle::ty::{
    self, AssocKind, FloatTy, GenericArgsRef, TraitRef, Ty, TyCtxt, TypeVisitableExt, TypingEnv,
};
use rustc_middle::util::Providers;
use rustc_span::{sym, Spanned, Symbol};
use rustc_trait_selection::traits::query::evaluate_obligation::InferCtxtExt;

use crate::mutants::{self, Location};
use crate::{calls, mutate};

type PromotedProvider = for<'tcx> fn(
    TyCtxt<'tcx>,
    LocalDefId,
) -> (
    &'tcx Steal<Body<'tcx>>,
    &'tcx Steal<IndexVec<Promoted, Body<'tcx>>>,
);

static DEFAULT_PROVIDER: OnceLock<PromotedProvider> = OnceLock::new();

/// How deep values nest, as in `Ok(Some(vec![(String::new(), 0)]))`.
const DEPTH: usize = 6;

/// The most values of a tuple, whose values are the product of its elements'.
const PRODUCT: usize = 16;

pub(crate) fn override_queries(providers: &mut Providers) {
    let _ = DEFAULT_PROVIDER.set(providers.queries.mir_promoted);
    providers.queries.mir_promoted = mir_promoted;
}

fn mir_promoted(
    tcx: TyCtxt<'_>,
    def: LocalDefId,
) -> (&Steal<Body<'_>>, &Steal<IndexVec<Promoted, Body<'_>>>) {
    let default = DEFAULT_PROVIDER
        .get()
        .expect("the default provider is saved first");
    let (body, promoted) = default(tcx, def);
    if !mutate::enabled() || !mutate::mutable(tcx, def) {
        return (body, promoted);
    }
    let Some(active) = mutate::active_function(tcx) else {
        return (body, promoted);
    };
    let mut body = body.steal();
    if body.tainted_by_errors.is_none() {
        calls::rewrite(tcx, &mut body, active, def);
        if let Some(target) = target(tcx, def) {
            replace(tcx, &mut body, active, &target);
        }
    }
    (tcx.alloc_steal_mir(body), promoted)
}

/// A body to mutate.
struct Target {
    location: Location,
    /// The body's only expression, which a value equal to it would not change.
    expression: Option<String>,
    /// A coroutine's arguments are itself and its resume argument, which it
    /// does not drop.
    coroutine: bool,
}

/// The functions cargo-mutants replaces the bodies of, among those
/// `mutate::mutable` allows: written in the source, not empty, and not the
/// outer function of an `async fn`, whose coroutine is mutated instead.
fn target(tcx: TyCtxt<'_>, def: LocalDefId) -> Option<Target> {
    let (function, coroutine) = match tcx.def_kind(def) {
        DefKind::Fn | DefKind::AssocFn => {
            if tcx.asyncness(def).is_async() {
                return None;
            }
            (def, false)
        }
        DefKind::Closure
            if tcx.coroutine_kind(def)
                == Some(CoroutineKind::Desugared(
                    CoroutineDesugaring::Async,
                    CoroutineSource::Fn,
                )) =>
        {
            (tcx.local_parent(def), true)
        }
        _ => return None,
    };
    // A macro's items, such as a derived `PartialEq::eq`, are not the source's.
    if tcx.def_span(function).from_expansion() {
        return None;
    }
    let block = user_block(tcx.hir_body_owned_by(def).value, coroutine)?;
    let mut expression = None;
    if block.stmts.is_empty() {
        expression = tcx.sess.source_map().span_to_snippet(block.expr?.span).ok();
    }
    // From the first statement to the last, as cargo-mutants locates the mutant.
    let first = block
        .stmts
        .first()
        .map(|statement| statement.span)
        .or(block.expr.map(|expr| expr.span))?;
    let last = block
        .expr
        .map(|expr| expr.span)
        .or(block.stmts.last().map(|statement| statement.span))?;
    // A macro's expansion, such as `vec![a]`, is located at its call.
    let location = mutate::location(tcx, first.source_callsite().to(last.source_callsite()))?;
    Some(Target {
        location,
        expression,
        coroutine,
    })
}

/// The block the source wrote as the body. An `async fn`'s coroutine body
/// first moves the arguments in, then evaluates that block.
fn user_block<'tcx>(
    value: &'tcx hir::Expr<'tcx>,
    coroutine: bool,
) -> Option<&'tcx hir::Block<'tcx>> {
    let hir::ExprKind::Block(block, _) = value.kind else {
        return None;
    };
    if !coroutine {
        return Some(block);
    }
    match block.expr?.kind {
        hir::ExprKind::DropTemps(inner) => user_block(inner, false),
        hir::ExprKind::Block(..) => user_block(block.expr?, false),
        _ => Some(block),
    }
}

/// A value of some type.
#[derive(Clone)]
struct Value<'tcx> {
    kind: ValueKind<'tcx>,
    ty: Ty<'tcx>,
    /// Rust for the value.
    text: String,
}

#[derive(Clone)]
enum ValueKind<'tcx> {
    Const(Const<'tcx>),
    Aggregate(AggregateKind<'tcx>, Vec<Value<'tcx>>),
    Call(DefId, GenericArgsRef<'tcx>, Vec<Value<'tcx>>),
    /// `[value; count]`.
    Repeat(Box<Value<'tcx>>, ty::Const<'tcx>),
    /// `&*value`, a shared reference from a `&mut`.
    Reborrow(Box<Value<'tcx>>),
}

struct Generator<'tcx> {
    tcx: TyCtxt<'tcx>,
    typing_env: TypingEnv<'tcx>,
}

impl<'tcx> Generator<'tcx> {
    fn constant(&self, ty: Ty<'tcx>, value: ConstValue, text: impl Into<String>) -> Value<'tcx> {
        Value {
            kind: ValueKind::Const(Const::Val(value, ty)),
            ty,
            text: text.into(),
        }
    }

    fn scalar(&self, ty: Ty<'tcx>, value: Scalar, text: &str) -> Value<'tcx> {
        self.constant(ty, ConstValue::Scalar(value), text)
    }

    /// The values cargo-mutants tries for `ty`, as far as they apply.
    fn values(&self, ty: Ty<'tcx>, depth: usize) -> Vec<Value<'tcx>> {
        let tcx = self.tcx;
        if depth == 0 {
            return self.default(ty).into_iter().collect();
        }
        match *ty.kind() {
            ty::Bool => vec![
                self.scalar(ty, Scalar::from_bool(true), "true"),
                self.scalar(ty, Scalar::from_bool(false), "false"),
            ],
            ty::Uint(_) => {
                let size = ty.primitive_size(tcx);
                vec![
                    self.scalar(ty, Scalar::from_uint(0u8, size), "0"),
                    self.scalar(ty, Scalar::from_uint(1u8, size), "1"),
                ]
            }
            ty::Int(_) => {
                let size = ty.primitive_size(tcx);
                vec![
                    self.scalar(ty, Scalar::from_int(0, size), "0"),
                    self.scalar(ty, Scalar::from_int(1, size), "1"),
                    self.scalar(ty, Scalar::from_int(-1, size), "-1"),
                ]
            }
            ty::Float(FloatTy::F64) => [(0.0, "0.0"), (1.0, "1.0"), (-1.0, "-1.0")]
                .into_iter()
                .map(|(value, text): (f64, &str)| {
                    self.scalar(
                        ty,
                        Scalar::from_f64(Double::from_bits(value.to_bits().into())),
                        text,
                    )
                })
                .collect(),
            ty::Float(FloatTy::F32) => [(0.0, "0.0"), (1.0, "1.0"), (-1.0, "-1.0")]
                .into_iter()
                .map(|(value, text): (f32, &str)| {
                    self.scalar(
                        ty,
                        Scalar::from_f32(Single::from_bits(value.to_bits().into())),
                        text,
                    )
                })
                .collect(),
            ty::Tuple(elements) if elements.is_empty() => {
                vec![self.constant(ty, ConstValue::ZeroSized, "()")]
            }
            ty::Tuple(elements) => {
                let mut products: Vec<Vec<Value<'tcx>>> = vec![vec![]];
                for element in elements {
                    let values = self.values(element, depth - 1);
                    products = products
                        .iter()
                        .flat_map(|prefix| {
                            values.iter().map(move |value| {
                                let mut product = prefix.clone();
                                product.push(value.clone());
                                product
                            })
                        })
                        .take(PRODUCT)
                        .collect();
                }
                products
                    .into_iter()
                    .map(|fields| {
                        let text = format!(
                            "({})",
                            fields
                                .iter()
                                .map(|field| field.text.as_str())
                                .collect::<Vec<_>>()
                                .join(", ")
                        );
                        Value {
                            kind: ValueKind::Aggregate(AggregateKind::Tuple, fields),
                            ty,
                            text,
                        }
                    })
                    .collect()
            }
            ty::Ref(_, inner, hir::Mutability::Not) if inner.is_str() => ["", "xyzzy"]
                .into_iter()
                .map(|text| {
                    let alloc_id = tcx.allocate_bytes_dedup(text.as_bytes(), 0);
                    let value = ConstValue::Slice {
                        alloc_id,
                        meta: text.len() as u64,
                    };
                    self.constant(ty, value, format!("{text:?}"))
                })
                .collect(),
            ty::Adt(adt, args) if tcx.is_diagnostic_item(sym::Option, adt.did()) => {
                let none = Value {
                    kind: ValueKind::Aggregate(
                        AggregateKind::Adt(adt.did(), 0usize.into(), args, None, None),
                        vec![],
                    ),
                    ty,
                    text: "None".into(),
                };
                std::iter::once(none)
                    .chain(self.variant(adt.did(), 1, args, ty, "Some", args.type_at(0), depth))
                    .collect()
            }
            ty::Adt(adt, args) if tcx.is_diagnostic_item(sym::Result, adt.did()) => {
                self.variant(adt.did(), 0, args, ty, "Ok", args.type_at(0), depth)
            }
            // `NonZero::new(1).unwrap()`, as a constant.
            ty::Adt(adt, args) if tcx.is_diagnostic_item(sym::NonZero, adt.did()) => {
                let integer = args.type_at(0);
                if !integer.is_integral() {
                    return vec![];
                }
                let size = integer.primitive_size(tcx);
                let mut values =
                    vec![self.scalar(ty, Scalar::from_uint(1u8, size), "1.try_into().unwrap()")];
                if integer.is_signed() {
                    values.push(self.scalar(
                        ty,
                        Scalar::from_int(-1, size),
                        "(-1).try_into().unwrap()",
                    ));
                }
                values
            }
            ty::Adt(adt, _) if tcx.lang_items().string() == Some(adt.did()) => {
                let str_ty = Ty::new_static_str(tcx);
                let xyzzy = self.values(str_ty, 1).into_iter().nth(1);
                self.default(ty)
                    .into_iter()
                    .chain(
                        xyzzy.and_then(|xyzzy| {
                            self.from(ty, xyzzy, |value| format!("{value}.into()"))
                        }),
                    )
                    .collect()
            }
            // A container or collection of its first type argument, such as
            // `Box<T, A>` or `HashSet<T, S>`, or a map of its first two.
            ty::Adt(_, args) => {
                let mut values: Vec<Value<'tcx>> = self.default(ty).into_iter().collect();
                let types: Vec<Ty<'tcx>> = args.types().collect();
                if let [element, ..] = types[..] {
                    for value in self.values(element, depth - 1) {
                        values.extend(
                            self.from(ty, value.clone(), |value| format!("{value}.into()")),
                        );
                        values.extend(self.collect(ty, element, value));
                    }
                }
                if let [key, item, ..] = types[..] {
                    let pair = Ty::new_tup(tcx, &[key, item]);
                    if self.implements_from_iterator(ty, pair) {
                        for value in self.values(pair, depth - 1) {
                            values.extend(self.collect(ty, pair, value));
                        }
                    }
                }
                values
            }
            // Without `Copy`, `[v; N]` would not compile.
            // Without `Copy`, `[v; N]` would not compile.
            // Every `[v; 0]` is the same value, which `default` gives once.
            ty::Array(element, count)
                if tcx.type_is_copy_modulo_regions(self.typing_env, element)
                    && count.try_to_target_usize(tcx) != Some(0) =>
            {
                let count_text = count
                    .try_to_target_usize(tcx)
                    .map_or_else(|| count.to_string(), |n| n.to_string());
                self.values(element, depth - 1)
                    .into_iter()
                    .map(|value| Value {
                        text: format!("[{}; {count_text}]", value.text),
                        kind: ValueKind::Repeat(Box::new(value), count),
                        ty,
                    })
                    .collect()
            }
            ty::Ref(_, inner, mutability) => {
                let leaked = match *inner.kind() {
                    ty::Slice(element) => self.leaked_vecs(element, depth),
                    _ if inner.is_sized(tcx, self.typing_env) => self.leaked_boxes(inner, depth),
                    _ => vec![],
                };
                if leaked.is_empty() {
                    return self.default(ty).into_iter().collect();
                }
                if mutability.is_mut() {
                    return leaked;
                }
                leaked
                    .into_iter()
                    .map(|value| Value {
                        text: value.text.clone(),
                        kind: ValueKind::Reborrow(Box::new(value)),
                        ty,
                    })
                    .collect()
            }
            ty::Never | ty::Alias(..) | ty::FnDef(..) | ty::Closure(..) | ty::Coroutine(..) => {
                vec![]
            }
            _ => self.default(ty).into_iter().collect(),
        }
    }

    /// `Variant(v)` for each value `v` of `field`.
    #[allow(clippy::too_many_arguments)]
    fn variant(
        &self,
        adt: DefId,
        variant: usize,
        args: GenericArgsRef<'tcx>,
        ty: Ty<'tcx>,
        name: &str,
        field: Ty<'tcx>,
        depth: usize,
    ) -> Vec<Value<'tcx>> {
        self.values(field, depth - 1)
            .into_iter()
            .map(|value| Value {
                text: format!("{name}({})", value.text),
                kind: ValueKind::Aggregate(
                    AggregateKind::Adt(adt, variant.into(), args, None, None),
                    vec![value],
                ),
                ty,
            })
            .collect()
    }

    /// `Vec::leak(Vec::new())`, then `Vec::leak(vec![v])` for each value `v`
    /// of `element`.
    fn leaked_vecs(&self, element: Ty<'tcx>, depth: usize) -> Vec<Value<'tcx>> {
        let tcx = self.tcx;
        let Some(vec) = tcx.get_diagnostic_item(sym::Vec) else {
            return vec![];
        };
        // `Vec<T>`, with the default allocator.
        let args = ty::GenericArgs::for_item(tcx, vec, |param, args| {
            if param.index == 0 {
                element.into()
            } else {
                tcx.type_of(param.def_id)
                    .instantiate(tcx, args)
                    .skip_normalization()
                    .into()
            }
        });
        let vec = Ty::new_adt(tcx, tcx.adt_def(vec), args);
        let empty = self.default(vec).map(|value| Value {
            text: "Vec::new()".into(),
            ..value
        });
        let singles = self
            .values(element, depth - 1)
            .into_iter()
            .filter_map(|value| {
                let text = format!("vec![{}]", value.text);
                self.collect(vec, element, value)
                    .map(|value| Value { text, ..value })
            });
        empty
            .into_iter()
            .chain(singles)
            .filter_map(|value| self.leak(value, "Vec"))
            .collect()
    }

    /// `Box::leak(Box::new(v))` for each value `v` of `inner`.
    fn leaked_boxes(&self, inner: Ty<'tcx>, depth: usize) -> Vec<Value<'tcx>> {
        let boxed = Ty::new_box(self.tcx, inner);
        self.values(inner, depth - 1)
            .into_iter()
            .filter_map(|value| self.from(boxed, value, |text| format!("Box::new({text})")))
            .filter_map(|value| self.leak(value, "Box"))
            .collect()
    }

    /// `Vec::leak(value)` or `Box::leak(value)`, a `&mut` to its contents.
    fn leak(&self, value: Value<'tcx>, type_name: &str) -> Option<Value<'tcx>> {
        let tcx = self.tcx;
        let (function, args) = self.inherent(value.ty, "leak")?;
        let output = tcx
            .fn_sig(function)
            .instantiate(tcx, args)
            .map(|signature| {
                tcx.instantiate_bound_regions_with_erased(signature)
                    .output()
            });
        let ty = tcx
            .try_normalize_erasing_regions(self.typing_env, output)
            .ok()?;
        Some(Value {
            text: format!("{type_name}::leak({})", value.text),
            kind: ValueKind::Call(function, args, vec![value]),
            ty,
        })
    }

    /// The function `name` of the inherent impl that is generic over all the
    /// parameters of `ty`'s ADT, such as `Vec::leak` of `impl<T, A> Vec<T, A>`,
    /// with the function's own lifetimes erased. It checks no where-clauses. The
    /// caller must know that the function's bounds hold, as they do for
    /// `Vec::leak` and `Box::leak` with the global allocator.
    fn inherent(&self, ty: Ty<'tcx>, name: &str) -> Option<(DefId, GenericArgsRef<'tcx>)> {
        let tcx = self.tcx;
        let ty::Adt(adt, args) = *ty.kind() else {
            return None;
        };
        let name = Symbol::intern(name);
        tcx.inherent_impls(adt.did())
            .iter()
            .find_map(|&implementation| {
                let ty::Adt(_, self_args) = *tcx
                    .type_of(implementation)
                    .instantiate_identity()
                    .skip_normalization()
                    .kind()
                else {
                    return None;
                };
                if self_args != ty::GenericArgs::identity_for_item(tcx, implementation) {
                    return None;
                }
                let function = tcx
                    .associated_items(implementation)
                    .filter_by_name_unhygienic(name)
                    .find(|item| matches!(item.kind, AssocKind::Fn { .. }))?
                    .def_id;
                let own_types = tcx
                    .generics_of(function)
                    .own_params
                    .iter()
                    .any(|param| !matches!(param.kind, ty::GenericParamDefKind::Lifetime));
                if own_types {
                    return None;
                }
                let function_args = ty::GenericArgs::for_item(tcx, function, |param, _| {
                    args.get(param.index as usize)
                        .copied()
                        .unwrap_or_else(|| tcx.lifetimes.re_erased.into())
                });
                Some((function, function_args))
            })
    }

    /// `Default::default()`, if `ty` implements `Default`.
    fn default(&self, ty: Ty<'tcx>) -> Option<Value<'tcx>> {
        let trait_def = self.tcx.get_diagnostic_item(sym::Default)?;
        let args = self.tcx.mk_args(&[ty.into()]);
        self.implements(trait_def, args).then_some(())?;
        let method = self.method(trait_def, Symbol::intern("default"))?;
        Some(Value {
            kind: ValueKind::Call(method, args, vec![]),
            ty,
            text: "Default::default()".into(),
        })
    }

    /// `From::from(value)`, if `ty` implements `From` of the value's type.
    fn from(
        &self,
        ty: Ty<'tcx>,
        value: Value<'tcx>,
        text: impl Fn(&str) -> String,
    ) -> Option<Value<'tcx>> {
        let trait_def = self.tcx.get_diagnostic_item(sym::From)?;
        let args = self.tcx.mk_args(&[ty.into(), value.ty.into()]);
        self.implements(trait_def, args).then_some(())?;
        let method = self.method(trait_def, sym::from)?;
        Some(Value {
            text: text(&value.text),
            kind: ValueKind::Call(method, args, vec![value]),
            ty,
        })
    }

    /// `FromIterator::from_iter([value])`, if `ty` implements `FromIterator`
    /// of `element`.
    fn collect(&self, ty: Ty<'tcx>, element: Ty<'tcx>, value: Value<'tcx>) -> Option<Value<'tcx>> {
        let tcx = self.tcx;
        let trait_def = tcx.get_diagnostic_item(sym::FromIterator)?;
        self.implements(trait_def, tcx.mk_args(&[ty.into(), element.into()]))
            .then_some(())?;
        let method = self.method(trait_def, sym::from_iter)?;
        let array = Ty::new_array(tcx, element, 1);
        let text = format!("[{}].into_iter().collect()", value.text);
        let array = Value {
            text: format!("[{}]", value.text),
            kind: ValueKind::Aggregate(AggregateKind::Array(element), vec![value]),
            ty: array,
        };
        let args = tcx.mk_args(&[ty.into(), element.into(), array.ty.into()]);
        Some(Value {
            text,
            kind: ValueKind::Call(method, args, vec![array]),
            ty,
        })
    }

    fn implements_from_iterator(&self, ty: Ty<'tcx>, element: Ty<'tcx>) -> bool {
        self.tcx
            .get_diagnostic_item(sym::FromIterator)
            .is_some_and(|trait_def| {
                self.implements(trait_def, self.tcx.mk_args(&[ty.into(), element.into()]))
            })
    }

    fn method(&self, trait_def: DefId, name: Symbol) -> Option<DefId> {
        self.tcx
            .associated_items(trait_def)
            .filter_by_name_unhygienic(name)
            .find(|item| matches!(item.kind, AssocKind::Fn { .. }))
            .map(|item| item.def_id)
    }

    fn implements(&self, trait_def: DefId, args: GenericArgsRef<'tcx>) -> bool {
        if args
            .iter()
            .any(|arg| arg.as_type().is_some_and(|ty| ty.has_opaque_types()))
        {
            return false;
        }
        let (infcx, param_env) = self.tcx.infer_ctxt().build_with_typing_env(self.typing_env);
        let trait_ref = TraitRef::new(self.tcx, trait_def, args);
        let obligation = Obligation::new(self.tcx, ObligationCause::dummy(), param_env, trait_ref);
        infcx.predicate_must_hold_modulo_regions(&obligation)
    }
}

/// The mutator name for a value, from the words of its text without their
/// paths: `rust_fn_value_some_neg_1` for `Some(-1)` and `rust_fn_value_leak_new_0`
/// for `Box::leak(Box::new(0))`.
fn mutator_name(text: &str) -> String {
    let mut name = String::from("rust_fn_value");
    match text {
        "()" => return name + "_unit",
        "\"\"" => return name + "_empty_string",
        _ => {}
    }
    let mut word = String::new();
    for (position, character) in text.char_indices() {
        if character.is_ascii_alphanumeric() {
            word.push(character.to_ascii_lowercase());
            continue;
        }
        if !word.is_empty() && !text[position..].starts_with("::") {
            name.push('_');
            name.push_str(&word);
        }
        word.clear();
        if character == '-' {
            name.push_str("_neg");
        }
    }
    if !word.is_empty() {
        name.push('_');
        name.push_str(&word);
    }
    name
}

/// Each value's mutator name, numbered when an earlier value has the same name
/// so that every mutant has its own identifier.
fn mutator_names(values: &[Value<'_>]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    values
        .iter()
        .map(|value| {
            let name = mutator_name(&value.text);
            let mut unique = name.clone();
            let mut number = 2;
            while !seen.insert(unique.clone()) {
                unique = format!("{name}_{number}");
                number += 1;
            }
            unique
        })
        .collect()
}

fn replace<'tcx>(tcx: TyCtxt<'tcx>, body: &mut Body<'tcx>, active: DefId, target: &Target) {
    let ty = body.local_decls[RETURN_PLACE].ty;
    let generator = Generator {
        tcx,
        typing_env: TypingEnv::non_body_analysis(tcx, body.source.def_id()),
    };
    let values: Vec<Value<'tcx>> = generator
        .values(ty, DEPTH)
        .into_iter()
        .filter(|value| target.expression.as_deref() != Some(value.text.as_str()))
        .collect();
    if values.is_empty() {
        return;
    }

    // Mutant code takes the runtime module's lint levels, because the MIR lints
    // run after this.
    let lint_root = tcx.local_def_id_to_hir_id(tcx.local_parent(active.expect_local()));
    let scope = body.source_scopes.push(SourceScopeData {
        span: body.span,
        parent_scope: Some(OUTERMOST_SOURCE_SCOPE),
        inlined: None,
        inlined_parent_scope: None,
        local_data: ClearCrossCrate::Set(SourceScopeLocalData { lint_root }),
    });
    let info = SourceInfo {
        span: body.span,
        scope,
    };
    let flag = body
        .local_decls
        .push(LocalDecl::new(tcx.types.bool, body.span));
    let typing_env = TypingEnv::non_body_analysis(tcx, body.source.def_id());
    let drops: Vec<_> = if target.coroutine {
        vec![]
    } else {
        body.args_iter()
            .filter(|&arg| body.local_decls[arg].ty.needs_drop(tcx, typing_env))
            .collect()
    };

    let mut builder = Builder { tcx, body, info };
    let original = std::mem::replace(
        &mut builder.body.basic_blocks.as_mut()[START_BLOCK],
        BasicBlockData::new(None, false),
    );
    let mut otherwise = builder.body.basic_blocks.as_mut().push(original);
    let names = mutator_names(&values);
    for (position, (value, name)) in values.iter().zip(&names).enumerate().rev() {
        let mut next = builder.block(vec![], TerminatorKind::Return);
        // The last argument's drop runs first, as it does on return.
        for &arg in &drops {
            next = builder.block(
                vec![],
                TerminatorKind::Drop {
                    place: Place::from(arg),
                    target: next,
                    unwind: UnwindAction::Terminate(UnwindTerminateReason::Abi),
                    replace: false,
                    drop: None,
                },
            );
        }
        let code = builder.emit(value, Place::return_place(), next);
        let encoding = mutants::encoding(name, &value.text, &target.location);
        let owner = builder.body.source.def_id();
        let record = builder.block(vec![], mutate::record(&encoding, owner, info, code).kind);
        let switch = builder.block(
            vec![],
            TerminatorKind::if_(Operand::Copy(Place::from(flag)), record, otherwise),
        );
        let hash = mutants::hash(&mutants::identifier(name, &target.location));
        let check = TerminatorKind::Call {
            func: Operand::function_handle(tcx, active, &[], info.span),
            args: Box::new([Spanned {
                node: Operand::const_from_scalar(
                    tcx,
                    tcx.types.u64,
                    Scalar::from_u64(hash),
                    info.span,
                ),
                span: info.span,
            }]),
            destination: Place::from(flag),
            target: Some(switch),
            unwind: UnwindAction::Terminate(UnwindTerminateReason::Abi),
            call_source: CallSource::Misc,
            fn_span: info.span,
        };
        if position == 0 {
            builder.body.basic_blocks.as_mut()[START_BLOCK] = BasicBlockData::new(
                Some(Terminator {
                    attributes: Default::default(),
                    source_info: info,
                    kind: check,
                }),
                false,
            );
        } else {
            otherwise = builder.block(vec![], check);
        }
    }
}

struct Builder<'a, 'tcx> {
    tcx: TyCtxt<'tcx>,
    body: &'a mut Body<'tcx>,
    info: SourceInfo,
}

impl<'tcx> Builder<'_, 'tcx> {
    fn block(
        &mut self,
        statements: Vec<Statement<'tcx>>,
        kind: TerminatorKind<'tcx>,
    ) -> BasicBlock {
        let terminator = Terminator {
            attributes: Default::default(),
            source_info: self.info,
            kind,
        };
        self.body
            .basic_blocks
            .as_mut()
            .push(BasicBlockData::new_stmts(
                statements,
                Some(terminator),
                false,
            ))
    }

    /// Blocks computing `value` into `place`, continuing at `next`.
    fn emit(&mut self, value: &Value<'tcx>, place: Place<'tcx>, next: BasicBlock) -> BasicBlock {
        let info = self.info;
        match &value.kind {
            ValueKind::Const(constant) => {
                let operand = Operand::Constant(Box::new(ConstOperand {
                    span: info.span,
                    user_ty: None,
                    const_: *constant,
                }));
                let assign =
                    StatementKind::Assign(Box::new((place, Rvalue::Use(operand, WithRetag::Yes))));
                self.block(
                    vec![Statement::new(info, assign)],
                    TerminatorKind::Goto { target: next },
                )
            }
            ValueKind::Aggregate(kind, fields) => {
                let temporaries: Vec<_> = fields
                    .iter()
                    .map(|field| {
                        self.body
                            .local_decls
                            .push(LocalDecl::new(field.ty, info.span))
                    })
                    .collect();
                let operands = temporaries
                    .iter()
                    .map(|&local| Operand::Move(Place::from(local)))
                    .collect();
                let assign = StatementKind::Assign(Box::new((
                    place,
                    Rvalue::Aggregate(Box::new(kind.clone()), operands),
                )));
                let mut entry = self.block(
                    vec![Statement::new(info, assign)],
                    TerminatorKind::Goto { target: next },
                );
                for (field, &local) in fields.iter().zip(&temporaries).rev() {
                    entry = self.emit(field, Place::from(local), entry);
                }
                entry
            }
            ValueKind::Call(method, args, arguments) => {
                let temporaries: Vec<_> = arguments
                    .iter()
                    .map(|argument| {
                        self.body
                            .local_decls
                            .push(LocalDecl::new(argument.ty, info.span))
                    })
                    .collect();
                let call = TerminatorKind::Call {
                    func: Operand::function_handle(self.tcx, *method, args, info.span),
                    args: temporaries
                        .iter()
                        .map(|&local| Spanned {
                            node: Operand::Move(Place::from(local)),
                            span: info.span,
                        })
                        .collect(),
                    destination: place,
                    target: Some(next),
                    unwind: UnwindAction::Terminate(UnwindTerminateReason::Abi),
                    call_source: CallSource::Misc,
                    fn_span: info.span,
                };
                let mut entry = self.block(vec![], call);
                for (argument, &local) in arguments.iter().zip(&temporaries).rev() {
                    entry = self.emit(argument, Place::from(local), entry);
                }
                entry
            }
            ValueKind::Repeat(element, count) => {
                let local = self
                    .body
                    .local_decls
                    .push(LocalDecl::new(element.ty, info.span));
                let repeat = Rvalue::Repeat(Operand::Copy(Place::from(local)), *count);
                let assign = StatementKind::Assign(Box::new((place, repeat)));
                let entry = self.block(
                    vec![Statement::new(info, assign)],
                    TerminatorKind::Goto { target: next },
                );
                self.emit(element, Place::from(local), entry)
            }
            ValueKind::Reborrow(inner) => {
                let local = self
                    .body
                    .local_decls
                    .push(LocalDecl::new(inner.ty, info.span));
                let reborrow = Rvalue::Ref(
                    self.tcx.lifetimes.re_erased,
                    BorrowKind::Shared,
                    self.tcx.mk_place_deref(Place::from(local)),
                );
                let assign = StatementKind::Assign(Box::new((place, reborrow)));
                let entry = self.block(
                    vec![Statement::new(info, assign)],
                    TerminatorKind::Goto { target: next },
                );
                self.emit(inner, Place::from(local), entry)
            }
        }
    }
}
