//! Mutants that skip a call or a struct field's value, which leave values for
//! drop elaboration to drop: Mull's `remove_void_call` and
//! `replace_scalar_call`, and cargo-mutants' deletion of a field from a struct
//! literal with a base. `bodies.rs`'s `mir_promoted` override calls them.

use std::collections::{BTreeMap, HashMap};

use rustc_abi::FieldIdx;
use rustc_apfloat::ieee::{Double, Single};
use rustc_apfloat::Float;
use rustc_hir::def_id::{DefId, LocalDefId};
use rustc_hir::intravisit::{self, Visitor};
use rustc_hir::{self as hir, StructTailExpr};
use rustc_middle::mir::interpret::Scalar;
use rustc_middle::mir::{
    AggregateKind, BasicBlock, BasicBlockData, Body, CallSource, ClearCrossCrate, Const,
    ConstOperand, ConstValue, LocalDecl, LocalDecls, Operand, Place, ProjectionElem, Rvalue,
    SourceInfo, SourceScopeData, SourceScopeLocalData, Statement, StatementKind, Terminator,
    TerminatorKind, UnwindAction, UnwindTerminateReason, WithRetag,
};
use rustc_middle::ty::{self, FloatTy, Ty, TyCtxt, TypingEnv};
use rustc_span::{sym, Span, Spanned, Symbol};

use crate::mutants::{self, Location};
use crate::mutate;

/// What the source wrote: calls, and struct literals with a base and their
/// fields, by the expression's span.
#[derive(Default)]
struct Sites {
    calls: HashMap<Span, Location>,
    structs: HashMap<Span, Vec<(Symbol, Location)>>,
}

fn sites(tcx: TyCtxt<'_>, def: LocalDefId) -> Sites {
    struct Collector<'tcx> {
        tcx: TyCtxt<'tcx>,
        sites: Sites,
    }

    impl<'tcx> Visitor<'tcx> for Collector<'tcx> {
        fn visit_expr(&mut self, expr: &'tcx hir::Expr<'tcx>) {
            match expr.kind {
                hir::ExprKind::Call(..) | hir::ExprKind::MethodCall(..) => {
                    if let Some(location) = mutate::location(self.tcx, expr.span) {
                        self.sites.calls.insert(expr.span, location);
                    }
                }
                hir::ExprKind::Struct(_, fields, StructTailExpr::Base(_)) => {
                    let fields: Vec<_> = fields
                        .iter()
                        .filter_map(|field| {
                            Some((field.ident.name, mutate::location(self.tcx, field.span)?))
                        })
                        .collect();
                    if !fields.is_empty() {
                        self.sites.structs.insert(expr.span, fields);
                    }
                }
                _ => {}
            }
            intravisit::walk_expr(self, expr);
        }
    }

    let mut collector = Collector {
        tcx,
        sites: Sites::default(),
    };
    if let Some(body) = tcx.hir_maybe_body_owned_by(def) {
        collector.visit_body(body);
    }
    collector.sites
}

/// A mutant of one call or statement: its name, replacement text and code.
struct Mutant<'tcx> {
    name: &'static str,
    replacement: &'static str,
    location: Location,
    kind: Kind<'tcx>,
}

enum Kind<'tcx> {
    /// The call is skipped, and its destination gets this value.
    Skip(Const<'tcx>),
    /// The aggregate statement is replaced by this one, and the value the
    /// original moved into the field is dropped.
    Statement(Statement<'tcx>, Option<Place<'tcx>>),
}

pub(crate) fn rewrite<'tcx>(
    tcx: TyCtxt<'tcx>,
    body: &mut Body<'tcx>,
    active: DefId,
    def: LocalDefId,
) {
    let sites = sites(tcx, def);
    if sites.calls.is_empty() && sites.structs.is_empty() {
        return;
    }

    let mut calls = Vec::new();
    let mut statements: BTreeMap<(BasicBlock, usize), Vec<Mutant<'tcx>>> = BTreeMap::new();
    for (block, data) in body.basic_blocks.iter_enumerated() {
        if data.is_cleanup {
            continue;
        }
        for (index, statement) in data.statements.iter().enumerate() {
            let StatementKind::Assign(assign) = &statement.kind else {
                continue;
            };
            let Some(fields) = sites.structs.get(&statement.source_info.span) else {
                continue;
            };
            let Rvalue::Aggregate(kind, operands) = &assign.1 else {
                continue;
            };
            let typing_env = TypingEnv::non_body_analysis(tcx, def);
            let mutants = field_mutants(
                tcx,
                &body.local_decls,
                typing_env,
                statement,
                assign.0,
                kind,
                operands,
                fields,
            );
            if !mutants.is_empty() {
                statements.insert((block, index), mutants);
            }
        }
        let Some(terminator) = &data.terminator else {
            continue;
        };
        let TerminatorKind::Call {
            func,
            destination,
            target: Some(_),
            call_source: CallSource::Normal,
            ..
        } = &terminator.kind
        else {
            continue;
        };
        let Some(location) = sites.calls.get(&terminator.source_info.span) else {
            continue;
        };
        // Removing `drop(x)` only moves the drop to the end of the scope.
        // Removing `forget(x)` would drop what the code gives away. Removing
        // an unsafe call could leave memory it should write uninitialized.
        if func.const_fn_def().is_some_and(|(callee, _)| {
            tcx.is_diagnostic_item(sym::mem_drop, callee)
                || tcx.is_diagnostic_item(sym::mem_forget, callee)
        }) {
            continue;
        }
        let callee = func.ty(&body.local_decls, tcx);
        if matches!(callee.kind(), ty::FnDef(..) | ty::FnPtr(..))
            && callee.fn_sig(tcx).safety().is_unsafe()
        {
            continue;
        }
        let ty = destination.ty(&body.local_decls, tcx).ty;
        let mutant = if ty.is_unit() {
            Mutant {
                name: "rust_remove_void_call",
                replacement: "",
                location: location.clone(),
                kind: Kind::Skip(Const::zero_sized(ty)),
            }
        } else if let Some(value) = forty_two(tcx, ty) {
            Mutant {
                name: "rust_replace_scalar_call",
                replacement: "42",
                location: location.clone(),
                kind: Kind::Skip(value),
            }
        } else {
            continue;
        };
        calls.push((block, mutant));
    }
    if calls.is_empty() && statements.is_empty() {
        return;
    }

    // Mutant code takes the runtime module's lint levels, because the MIR lints
    // run after this.
    let lint_root = tcx.local_def_id_to_hir_id(tcx.local_parent(active.expect_local()));
    let flag = body
        .local_decls
        .push(LocalDecl::new(tcx.types.bool, body.span));
    let mut builder = Builder {
        tcx,
        body,
        active,
        flag,
        lint_root,
    };
    for (block, mutant) in calls {
        builder.skip_call(block, mutant);
    }
    // Later statements first, so that splitting a block leaves the indices of
    // the earlier ones valid.
    for ((block, index), mutants) in statements.into_iter().rev() {
        builder.replace_statement(block, index, mutants);
    }
}

/// `42` of an integer or float type.
pub(crate) fn forty_two<'tcx>(tcx: TyCtxt<'tcx>, ty: Ty<'tcx>) -> Option<Const<'tcx>> {
    let scalar = match *ty.kind() {
        ty::Int(_) => Scalar::from_int(42, ty.primitive_size(tcx)),
        ty::Uint(_) => Scalar::from_uint(42u8, ty.primitive_size(tcx)),
        ty::Float(FloatTy::F64) => Scalar::from_f64(Double::from_bits(42f64.to_bits().into())),
        ty::Float(FloatTy::F32) => Scalar::from_f32(Single::from_bits(42f32.to_bits().into())),
        _ => return None,
    };
    Some(Const::Val(ConstValue::Scalar(scalar), ty))
}

/// `S { f: x, ..base }` with `f` taken from `base` instead, for each field the
/// source wrote. The fields the source left out show which place holds the
/// base: MIR building takes each from that place.
#[allow(clippy::too_many_arguments)]
fn field_mutants<'tcx>(
    tcx: TyCtxt<'tcx>,
    local_decls: &LocalDecls<'tcx>,
    typing_env: TypingEnv<'tcx>,
    statement: &Statement<'tcx>,
    place: Place<'tcx>,
    kind: &AggregateKind<'tcx>,
    operands: &rustc_index::IndexVec<FieldIdx, Operand<'tcx>>,
    fields: &[(Symbol, Location)],
) -> Vec<Mutant<'tcx>> {
    let AggregateKind::Adt(adt, variant, ..) = *kind else {
        return vec![];
    };
    let variant = tcx.adt_def(adt).variant(variant);
    let written: Vec<(FieldIdx, &Location)> = fields
        .iter()
        .filter_map(|(name, location)| {
            let index = variant
                .fields
                .iter()
                .position(|field| field.name == *name)?;
            Some((FieldIdx::from_usize(index), location))
        })
        .collect();
    let mut base = None;
    for (index, operand) in operands.iter_enumerated() {
        if written.iter().any(|(written, _)| *written == index) {
            continue;
        }
        let (Operand::Copy(from) | Operand::Move(from)) = operand else {
            return vec![];
        };
        let Some((prefix, ProjectionElem::Field(field, _))) = from.as_ref().last_projection()
        else {
            return vec![];
        };
        if field != index
            || base.is_some_and(|base: rustc_middle::mir::PlaceRef<'_>| base != prefix)
        {
            return vec![];
        }
        base = Some(prefix);
    }
    let Some(base) = base else { return vec![] };
    // A field is copied if its type is `Copy` and moved otherwise. Only a
    // temporary base, as in `..Default::default()`, can give up a moved field.
    // The source may still use a variable's field. A field behind a reference
    // can't move.
    let owned = !base
        .projection
        .iter()
        .any(|element| matches!(element, ProjectionElem::Deref))
        && !local_decls[base.local].is_user_variable();
    let base = Place {
        local: base.local,
        projection: tcx.mk_place_elems(base.projection),
    };
    written
        .into_iter()
        .filter_map(|(index, location)| {
            let ty = operands[index].ty(local_decls, tcx);
            let from_base = tcx.mk_place_field(base, index, ty);
            let copy = tcx.type_is_copy_modulo_regions(typing_env, ty);
            if !copy && !owned {
                return None;
            }
            let mut replaced = operands.clone();
            let unused = match &operands[index] {
                Operand::Move(value) if !copy => Some(*value),
                _ => None,
            };
            replaced[index] = if copy {
                Operand::Copy(from_base)
            } else {
                Operand::Move(from_base)
            };
            let rvalue = Rvalue::Aggregate(Box::new(kind.clone()), replaced);
            Some(Mutant {
                name: "rust_delete_struct_field",
                replacement: "",
                location: location.clone(),
                kind: Kind::Statement(
                    Statement::new(
                        statement.source_info,
                        StatementKind::Assign(Box::new((place, rvalue))),
                    ),
                    unused,
                ),
            })
        })
        .collect()
}

struct Builder<'a, 'tcx> {
    tcx: TyCtxt<'tcx>,
    body: &'a mut Body<'tcx>,
    active: DefId,
    flag: rustc_middle::mir::Local,
    lint_root: hir::HirId,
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

    /// The mutant code's source info: its own scope with the runtime module's
    /// lint levels.
    fn mutant_info(&mut self, source_info: SourceInfo) -> SourceInfo {
        let scope = self.body.source_scopes.push(SourceScopeData {
            span: self.body.source_scopes[source_info.scope].span,
            parent_scope: Some(source_info.scope),
            inlined: None,
            inlined_parent_scope: None,
            local_data: ClearCrossCrate::Set(SourceScopeLocalData {
                lint_root: self.lint_root,
            }),
        });
        SourceInfo {
            scope,
            ..source_info
        }
    }

    /// Replaces the call ending `block` with a check selecting the mutant,
    /// which writes its value to the call's destination and continues.
    fn skip_call(&mut self, block: BasicBlock, mutant: Mutant<'tcx>) {
        let call = self.body.basic_blocks.as_mut()[block]
            .terminator
            .take()
            .expect("the call");
        let source_info = call.source_info;
        let TerminatorKind::Call {
            destination,
            target: Some(target),
            unwind,
            ..
        } = call.kind
        else {
            unreachable!()
        };
        // MIR building no longer drops what the call moves, so a mutant
        // skipping it drops those values itself.
        let TerminatorKind::Call { args, .. } = &call.kind else {
            unreachable!()
        };
        let moved: Vec<Place<'tcx>> = args
            .iter()
            .filter_map(|arg| match arg.node {
                Operand::Move(place) => Some(place),
                _ => None,
            })
            .collect();
        let original = self.block(vec![], call);
        let Kind::Skip(value) = mutant.kind else {
            unreachable!()
        };
        let info = self.mutant_info(source_info);
        // A drop that panics unwinds as the call would have.
        let next = self.drops(&moved, info, target, unwind);
        let operand = Operand::Constant(Box::new(ConstOperand {
            span: info.span,
            user_ty: None,
            const_: value,
        }));
        let assign = StatementKind::Assign(Box::new((
            destination,
            Rvalue::Use(operand, WithRetag::Yes),
        )));
        let code = self.block(
            vec![Statement::new(info, assign)],
            Terminator {
                attributes: Default::default(),
                source_info: info,
                kind: TerminatorKind::Goto { target: next },
            },
        );
        self.link(
            block,
            &[(mutant.name, mutant.replacement, mutant.location, code)],
            original,
            source_info,
        );
    }

    /// Splits the statement at `index` of `block` into a chain of checks that
    /// select one of `mutants` or the original, all continuing after it.
    fn replace_statement(&mut self, block: BasicBlock, index: usize, mutants: Vec<Mutant<'tcx>>) {
        let data = &mut self.body.basic_blocks.as_mut()[block];
        let after = data.statements.split_off(index + 1);
        let original = data.statements.pop().expect("the statement");
        let terminator = data.terminator.take();
        let source_info = original.source_info;
        let rest = self
            .body
            .basic_blocks
            .as_mut()
            .push(BasicBlockData::new_stmts(after, terminator, false));
        let goto_rest = Terminator {
            attributes: Default::default(),
            source_info,
            kind: TerminatorKind::Goto { target: rest },
        };
        let unmutated = self.block(vec![original], goto_rest.clone());
        let mut links = Vec::new();
        for mutant in mutants {
            let Kind::Statement(mut statement, unused) = mutant.kind else {
                unreachable!()
            };
            let info = self.mutant_info(source_info);
            statement.source_info = info;
            let unused: Vec<_> = unused.into_iter().collect();
            let next = self.drops(
                &unused,
                info,
                rest,
                UnwindAction::Terminate(UnwindTerminateReason::Abi),
            );
            let code = self.block(
                vec![statement],
                Terminator {
                    attributes: Default::default(),
                    source_info: info,
                    kind: TerminatorKind::Goto { target: next },
                },
            );
            links.push((mutant.name, mutant.replacement, mutant.location, code));
        }
        self.link(block, &links, unmutated, source_info);
    }

    /// Drops of `places`, continuing at `target`. Drop elaboration drops only
    /// those still initialized.
    fn drops(
        &mut self,
        places: &[Place<'tcx>],
        info: SourceInfo,
        target: BasicBlock,
        unwind: UnwindAction,
    ) -> BasicBlock {
        // A drop of a reference does nothing, and would be a second use of a
        // two-phase borrow.
        let typing_env = TypingEnv::non_body_analysis(self.tcx, self.body.source.def_id());
        let mut next = target;
        for &place in places.iter().rev() {
            if !place
                .ty(&self.body.local_decls, self.tcx)
                .ty
                .needs_drop(self.tcx, typing_env)
            {
                continue;
            }
            next = self.block(
                vec![],
                Terminator {
                    attributes: Default::default(),
                    source_info: info,
                    kind: TerminatorKind::Drop {
                        place,
                        target: next,
                        unwind,
                        replace: false,
                        drop: None,
                    },
                },
            );
        }
        next
    }

    /// Ends `block` with a chain of checks, each of which continues at its
    /// mutant's code when set, and the last at `otherwise` when none is.
    fn link(
        &mut self,
        block: BasicBlock,
        mutants: &[(&'static str, &'static str, Location, BasicBlock)],
        mut otherwise: BasicBlock,
        source_info: SourceInfo,
    ) {
        let tcx = self.tcx;
        let span = source_info.span;
        for (position, (name, replacement, location, code)) in mutants.iter().enumerate().rev() {
            let encoding = mutants::encoding(name, replacement, location);
            let owner = self.body.source.def_id();
            let record = self.block(vec![], mutate::record(&encoding, owner, source_info, *code));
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
            let hash = mutants::hash(&mutants::identifier(name, location));
            let check = Terminator {
                attributes: Default::default(),
                source_info,
                kind: TerminatorKind::Call {
                    func: Operand::function_handle(tcx, self.active, &[], span),
                    args: Box::new([Spanned {
                        node: Operand::const_from_scalar(
                            tcx,
                            tcx.types.u64,
                            Scalar::from_u64(hash),
                            span,
                        ),
                        span,
                    }]),
                    destination: Place::from(self.flag),
                    target: Some(switch),
                    unwind: UnwindAction::Terminate(UnwindTerminateReason::Abi),
                    call_source: CallSource::Misc,
                    fn_span: span,
                },
            };
            if position == 0 {
                self.body.basic_blocks.as_mut()[block].terminator = Some(check);
            } else {
                otherwise = self.block(vec![], check);
            }
        }
    }
}
