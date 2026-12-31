//! One-time translation of typed syntax into the shared primitive vocabulary.
//! Availability, restitution and read checks intentionally live in Engine.
use super::*;
use crate::{
    Program,
    ast::{self, Identified, NodeId, ScopeId},
    body_typer::{BodyKey, BodyTyping},
    symbol::SymbolId,
    types::{self, ParameterContract, Substitution, Type, TypeId, TypeTable},
};
use std::collections::{BTreeMap, HashMap, HashSet};
mod asynchronous;
mod control;
mod independent;
mod protocols;

const TEMP: ParameterContract = ParameterContract {
    send: false,
    retain: false,
    read: false,
};
pub(super) fn gap(message: impl Into<String>) -> ValidationError {
    ValidationError::ImplementationGap(message.into())
}
fn id(v: &impl Identified) -> NodeId {
    v.node_id().expect("indexed AST")
}

#[derive(Clone)]
struct Value {
    place: Place,
    ty: TypeId,
    owned: bool,
}
#[derive(Clone, Copy)]
struct LoopTarget {
    next: BlockId,
    end: BlockId,
    depth: usize,
}

pub(super) struct Lowerer<'a> {
    program: &'a Program,
    types: &'a mut TypeTable,
    shapes: &'a mut ShapeTable,
    context: Option<&'a BodyTyping>,
    substitution: Substitution,
    env: HashMap<SymbolId, Place>,
    graph: FlowGraph,
    origins: HashMap<BlockId, NodeId>,
    current: Option<BlockId>,
    depth: usize,
    next_slot: usize,
    construction: Option<Value>,
    caller_scoped: bool,
    /// Expression whose result goes directly to the receiving scope. This
    /// never changes limits already installed on a value or its contents.
    direct_result: Option<NodeId>,
    forwarded: HashSet<NodeId>,
    loops: Vec<LoopTarget>,
    rhs_mutations: BodyRhsMutations,
    places: effects::BodyPlaces,
    /// Produced immutable operands already resolved by the upper value/type
    /// stages. This selects scalar return materialization without inspecting a
    /// callee body or pretending that an input possession is a constant.
    constant_slots: HashSet<SlotId>,
}
impl<'a> Lowerer<'a> {
    #[cfg(test)]
    pub fn compile(
        program: &'a Program,
        types: &'a mut TypeTable,
        shapes: &'a mut ShapeTable,
        key: BodyKey,
    ) -> Result<CallableEffects, ValidationError> {
        Self::compile_with_mutations(program, types, shapes, key).map(|(code, ..)| code)
    }

    pub fn compile_with_mutations(
        program: &'a Program,
        types: &'a mut TypeTable,
        shapes: &'a mut ShapeTable,
        key: BodyKey,
    ) -> Result<
        (
            CallableEffects,
            BodyRhsMutations,
            effects::BodyPlaces,
            HashSet<NodeId>,
            usize,
        ),
        ValidationError,
    > {
        let context = program.body_types().get(&key).or_else(|| {
            program
                .body_types()
                .for_node(key.declaration)
                .find(|c| c.key.arguments == key.arguments)
        });
        let mut substitution = Substitution::default();
        for &(s, t) in &key.arguments {
            substitution.insert(s, t);
        }
        let mut l = Self {
            program,
            types,
            shapes,
            context,
            substitution,
            env: HashMap::new(),
            graph: FlowGraph {
                entry: BlockId(0),
                blocks: vec![],
            },
            origins: HashMap::new(),
            current: None,
            depth: 1,
            next_slot: 0,
            construction: None,
            caller_scoped: program
                .signature_of(key.declaration)
                .is_some_and(|s| s.return_contract.caller_scoped),
            direct_result: None,
            forwarded: HashSet::new(),
            loops: vec![],
            rhs_mutations: BodyRhsMutations::new(),
            places: HashMap::new(),
            constant_slots: HashSet::new(),
        };
        let entry = l.block(key.declaration);
        l.current = Some(entry);
        let component = program
            .node(key.declaration)
            .ok_or_else(|| gap("missing callable AST"))?;
        let body;
        let return_type;
        let mut parameters = vec![];
        let mut captures = vec![];
        if let Some(sig) = program.signature_of(key.declaration) {
            return_type = l.substitute(program.function_return_type(sig.symbol).unwrap())?;
            for p in sig.receiver.iter().chain(&sig.parameters) {
                let ty = l.substitute(
                    p.ty.type_id()
                        .ok_or_else(|| gap("unresolved parameter shape"))?,
                )?;
                let slot = l.slot();
                l.declare_place(p.symbol, Place::whole(slot));
                parameters.push(EffectParameter {
                    slot,
                    origin: LabelOrigin::Binding(p.symbol),
                    ty,
                    // A synchronous consuming call keeps the definitive slot
                    // in the caller until the body returns. The body gets an
                    // ordinary temporary acquisition of that exact slot.
                    contract: if sig.drops && !sig.is_async && parameters.is_empty() {
                        ParameterContract {
                            retain: false,
                            ..p.contract
                        }
                    } else {
                        p.contract
                    },
                    descriptor: false,
                });
            }
            body = if let Some(f) = component.as_any().downcast_ref::<ast::FunctionDefinition>() {
                &f.body
            } else if let Some(c) = component
                .as_any()
                .downcast_ref::<ast::ConstructorDefinition>()
            {
                let signature = program
                    .signatures()
                    .constructor_at(key.declaration)
                    .ok_or_else(|| gap("missing saved construction signature"))?;
                let ty = l.substitute(signature.constructed_type)?;
                let value =
                    l.reserve_value(id(c), LabelOrigin::Binding(signature.self_value.symbol), ty)?;
                l.emit(
                    id(c),
                    FlowInstruction::BeginInitialization(value.place.clone()),
                );
                if let Some(Type::Struct { symbol, .. }) = l.types.get(ty)
                    && let Some(provider) = program.signatures().providers.get(symbol)
                {
                    let field = Component::Field(provider.field);
                    let seq = l
                        .shapes
                        .get(ty)
                        .and_then(|v| v.children.get(&field))
                        .ok_or_else(|| gap("missing provider field shape"))?
                        .ty;
                    let element = l
                        .shapes
                        .sequence_element(seq)
                        .ok_or_else(|| gap("missing provider item shape"))?;
                    if !l.tracked_element(element)? {
                        l.emit(
                            id(c),
                            FlowInstruction::RuntimeExtent(value.place.component(field)),
                        );
                    }
                }
                l.declare_place(signature.self_value.symbol, value.place.clone());
                l.construction = Some(value);
                &c.body
            } else if let Some(m) = component.as_any().downcast_ref::<ast::MethodDefinition>() {
                &m.body
            } else {
                return Err(gap("callable signature has no executable body"));
            };
        } else if let Some(c) = component.as_any().downcast_ref::<ast::ClosureExpression>() {
            let ty = l.ty(key.declaration)?;
            let Some(Type::Callable(callable) | Type::Future(callable)) = l.types.get(ty).cloned()
            else {
                return Err(gap("missing closure interface"));
            };
            return_type = callable.return_type;
            for (index, (p, &ty)) in c.parameters.iter().zip(&callable.parameters).enumerate() {
                let symbol = l.declared(id(p))?;
                let slot = l.slot();
                l.declare_place(symbol, Place::whole(slot));
                parameters.push(EffectParameter {
                    slot,
                    origin: LabelOrigin::Binding(symbol),
                    ty,
                    contract: callable.contracts[index],
                    descriptor: false,
                });
            }
            captures = super::shapes::closure_captures(program, key.declaration);
            if c.deferred {
                for (i, &symbol) in captures.iter().enumerate() {
                    let slot = l.slot();
                    l.declare_place(symbol, Place::whole(slot));
                    parameters.push(EffectParameter {
                        slot,
                        origin: LabelOrigin::Binding(symbol),
                        ty: callable.parameters[i],
                        contract: callable.contracts[i],
                        descriptor: false,
                    });
                }
                captures.clear();
            } else {
                let descriptor = l.slot();
                parameters.push(EffectParameter {
                    slot: descriptor,
                    origin: LabelOrigin::Temporary(key.declaration),
                    ty,
                    contract: TEMP,
                    descriptor: true,
                });
                for &s in &captures {
                    l.declare_place(s, Place::whole(descriptor).component(Component::Field(s)));
                }
            }
            body = &c.body;
        } else if component.as_any().is::<ast::EnumVariant>() {
            let symbol = l.declared(key.declaration)?;
            let signature = program
                .signatures()
                .variant(symbol)
                .ok_or_else(|| gap("missing variant signature"))?;
            let ty = l.substitute(signature.enum_type)?;
            let mut components = BTreeMap::new();
            for (i, &payload) in signature.payload.iter().enumerate() {
                let ty = l.substitute(payload)?;
                let slot = l.slot();
                parameters.push(EffectParameter {
                    slot,
                    origin: LabelOrigin::Temporary(key.declaration),
                    ty,
                    contract: TEMP,
                    descriptor: false,
                });
                let value = l.initialized(
                    key.declaration,
                    Value {
                        place: Place::whole(slot),
                        ty,
                        owned: false,
                    },
                );
                components.insert(Component::Alternative(symbol, i as u64), value.place);
            }
            let value = l.bind(
                key.declaration,
                LabelOrigin::Temporary(key.declaration),
                ValueInit::Aggregate { ty, components },
                ty,
            );
            let shape = l.shape(ty)?;
            l.emit(
                key.declaration,
                FlowInstruction::Expand {
                    source: value.place.clone(),
                    shape,
                },
            );
            l.emit(
                key.declaration,
                FlowInstruction::RestrictAlternatives {
                    source: value.place.clone(),
                    allowed: std::collections::BTreeSet::from([symbol]),
                },
            );
            l.end(Terminator::Exit {
                unwind: 1,
                value: Some(value.place.slot),
            });
            let parameter_scope = program.symbols().symbol(symbol).unwrap().scope_id;
            return Ok((
                CallableEffects {
                    key,
                    parameter_scope,
                    parameters,
                    return_type: ty,
                    graph: l.graph,
                    origins: l.origins,
                    captures,
                    is_async: false,
                    return_contract: None,
                },
                l.rhs_mutations,
                l.places,
                l.forwarded,
                l.next_slot,
            ));
        } else {
            return Err(gap("callable kind has no compiled effect program"));
        }
        let parameter_scope = l.opened(key.declaration)?;
        l.body(body, l.construction.is_none())?;
        if l.current.is_some() {
            l.return_value(key.declaration, None)?;
        }
        let is_async = program
            .signature_of(key.declaration)
            .is_some_and(|s| s.is_async)
            || component
                .as_any()
                .downcast_ref::<ast::ClosureExpression>()
                .is_some_and(|c| c.deferred);
        let return_contract = program
            .signature_of(key.declaration)
            .map(|signature| signature.return_contract.clone())
            .or_else(|| is_async.then(|| asynchronous::block_outputs(&l.graph, &parameters)));
        Ok((
            CallableEffects {
                key,
                parameter_scope,
                parameters,
                return_type,
                graph: l.graph,
                origins: l.origins,
                captures,
                is_async,
                return_contract,
            },
            l.rhs_mutations,
            l.places,
            l.forwarded,
            l.next_slot,
        ))
    }
    fn substitute(&mut self, ty: TypeId) -> Result<TypeId, ValidationError> {
        self.substitution
            .apply(self.types, ty)
            .map_err(|e| gap(e.to_string()))
    }
    fn ty(&mut self, n: NodeId) -> Result<TypeId, ValidationError> {
        let t = self
            .context
            .and_then(|c| c.type_of(n))
            .or_else(|| self.program.type_of(n))
            .ok_or_else(|| gap(format!("missing saved type for {n:?}")))?;
        self.substitute(t)
    }
    fn shape(&mut self, ty: TypeId) -> Result<ValueShape, ValidationError> {
        let mut b = ShapeBuilder::with_table(self.program, self.types, std::mem::take(self.shapes));
        let result = b.shape(ty);
        *self.shapes = b.into_table();
        result
    }
    /// A definitive field may still refer to the original storage of a
    /// retained constructor argument. A count alone cannot keep that storage
    /// alive. Use the same rule for creation, publication and removal.
    fn tracked_element(&mut self, element: TypeId) -> Result<bool, ValidationError> {
        if self
            .shape(element)?
            .requires_item_identity(self.types, self.shapes)
        {
            return Ok(true);
        }
        let Some(Type::Struct { symbol, arguments }) = self.types.get(element) else {
            return Ok(false);
        };
        let symbols = self.program.symbols();
        let data = symbols.symbol(*symbol).unwrap();
        let Some(ctor) = data
            .member_scope
            .and_then(|scope| symbols.lookup_local(scope, "new"))
            .and_then(|id| self.program.signature(id))
        else {
            return Ok(false);
        };
        let mut env = Substitution::default();
        for (&formal, &actual) in data.generic_parameters.iter().zip(arguments) {
            env.insert(formal, actual);
        }
        for source in ctor.return_contract.alternatives.iter().flatten() {
            let input = &ctor.parameters[source.parameter];
            let Some(ty) = input.ty.type_id() else {
                return Ok(true);
            };
            let ty = env.apply(self.types, ty).map_err(|e| gap(e.to_string()))?;
            if !self.scalar(ty) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn opened(&self, n: NodeId) -> Result<ScopeId, ValidationError> {
        self.program
            .introduced_scopes(n)
            .first()
            .copied()
            .ok_or_else(|| gap(format!("missing saved opened scope {n:?}")))
    }
    fn declared(&self, n: NodeId) -> Result<SymbolId, ValidationError> {
        self.program
            .declared_symbols(n)
            .and_then(|v| v.first())
            .copied()
            .or_else(|| {
                self.program
                    .parent(n)
                    .and_then(|p| self.program.declared_symbols(p))
                    .and_then(|v| v.first())
                    .copied()
            })
            .or_else(|| {
                let parent = self.program.parent(n)?;
                if !self
                    .program
                    .node(parent)?
                    .as_any()
                    .is::<ast::TupleBinding>()
                {
                    return None;
                }
                let index = self
                    .program
                    .children(parent)?
                    .iter()
                    .position(|&child| child == n)?;
                let declaration = self.program.parent(parent)?;
                self.program
                    .declared_symbols(declaration)?
                    .get(index)
                    .copied()
            })
            .ok_or_else(|| gap(format!("missing saved declaration {n:?}")))
    }
    fn name_symbol(&self, n: NodeId) -> Result<SymbolId, ValidationError> {
        self.context
            .and_then(|c| c.callables.static_path(n))
            .or_else(|| self.program.callable_types().static_path(n))
            .map(|p| p.symbol)
            .map(Ok)
            .unwrap_or_else(|| self.symbol(n))
    }
    fn symbol(&self, n: NodeId) -> Result<SymbolId, ValidationError> {
        self.program
            .symbol_of(n)
            .or_else(|| {
                self.program
                    .children(n)
                    .into_iter()
                    .flatten()
                    .find_map(|&c| self.program.symbol_of(c))
            })
            .ok_or_else(|| gap(format!("missing saved symbol {n:?}")))
    }
    fn slot(&mut self) -> SlotId {
        let s = SlotId(self.next_slot);
        self.next_slot += 1;
        s
    }
    fn block(&mut self, n: NodeId) -> BlockId {
        let b = BlockId(self.graph.blocks.len());
        self.graph.blocks.push(FlowBlock {
            instructions: vec![],
            terminator: Terminator::Halt,
        });
        self.origins.insert(b, n);
        b
    }
    fn emit(&mut self, n: NodeId, i: FlowInstruction) {
        if let Some(b) = self.current {
            self.graph.blocks[b.0]
                .instructions
                .push(LocatedInstruction {
                    node: n,
                    instruction: i,
                });
        }
    }
    fn emit_assignment(
        &mut self,
        node: NodeId,
        source_node: NodeId,
        receiving_role: NodeId,
        target: Place,
        source: &Value,
        effect: AssignmentEffect,
        acquired: bool,
        request: Option<&OwnershipScopeMutation>,
    ) -> Result<(), ValidationError> {
        if let Some(block) = self.current {
            let index = self.graph.blocks[block.0].instructions.len();
            let mut mutation = PreparedRhsMutation::complete(
                request,
                source_node,
                receiving_role,
                source.ty,
                self.scalar(source.ty),
                effect,
            )?;
            // Assignments to existing places can construct a fresh tag in
            // place. Declarations and constructor initialization still bind
            // storage, and a named enum operand still transfers ownership.
            if effect == AssignmentEffect::Produced
                && self
                    .program
                    .node(node)
                    .is_some_and(|n| n.as_any().is::<ast::Assignment>())
                && !self
                    .construction
                    .as_ref()
                    .is_some_and(|c| c.place.slot == target.slot)
                && self.types.is_tag_only_enum(source.ty)
                && !self.types.is_scoped(source.ty)
                && !self.types.is_read(source.ty)
                && self
                    .program
                    .node(source_node)
                    .is_some_and(|node| node.as_any().is::<ast::NameExpression>())
            {
                mutation.inline_variant = Some(self.name_symbol(source_node)?).filter(|&id| {
                    self.program
                        .symbols()
                        .symbol(id)
                        .is_some_and(|s| s.kind == crate::symbol::SymbolKind::Variant)
                });
            }
            self.rhs_mutations.insert((block, index), mutation);
            self.emit(
                node,
                FlowInstruction::Assign {
                    target,
                    source: source.place.clone(),
                    effect,
                    acquired,
                },
            );
        }
        Ok(())
    }

    fn end(&mut self, t: Terminator) {
        if let Some(b) = self.current.take() {
            self.graph.blocks[b.0].terminator = t;
        }
    }
    fn bind(&mut self, n: NodeId, origin: LabelOrigin, value: ValueInit, ty: TypeId) -> Value {
        let slot = self.slot();
        let constant = match &value {
            ValueInit::Constant(_) => true,
            ValueInit::Move(source) | ValueInit::Acquire { source, .. } =>
                source.path.is_empty() && self.constant_slots.contains(&source.slot),
            _ => false,
        };
        if constant { self.constant_slots.insert(slot); }
        self.emit(
            n,
            FlowInstruction::Bind {
                slot,
                origin,
                value,
            },
        );
        Value {
            place: Place::whole(slot),
            ty,
            owned: true,
        }
    }
    fn fresh(&mut self, n: NodeId, ty: TypeId) -> Result<Value, ValidationError> {
        let shape = self.shape(ty)?;
        Ok(self.bind(n, LabelOrigin::Temporary(n), ValueInit::Fresh(shape), ty))
    }
    fn scalar(&self, ty: TypeId) -> bool {
        matches!(self.types.get(ty),Some(Type::Builtin(b)) if *b!=ast::BuiltinTypeKind::Str)
    }
    fn read(&mut self, n: NodeId, v: &Value) {
        self.emit(
            n,
            FlowInstruction::Access {
                source: v.place.clone(),
                write: false,
            },
        );
    }
    fn acquire(&mut self, n: NodeId, v: Value, contract: ParameterContract) -> Value {
        self.bind(
            n,
            LabelOrigin::Temporary(n),
            ValueInit::Acquire {
                source: v.place,
                contract,
            },
            v.ty,
        )
    }
    fn initialized(&mut self, n: NodeId, v: Value) -> Value {
        let init = if self.scalar(v.ty) {
            ValueInit::Copy(v.place.clone())
        } else if v.owned {
            ValueInit::Move(v.place.clone())
        } else {
            ValueInit::Acquire {
                source: v.place.clone(),
                contract: TEMP,
            }
        };
        let result = self.bind(n, LabelOrigin::Temporary(n), init, v.ty);
        if v.owned && self.scalar(v.ty) {
            self.emit(n, FlowInstruction::Finalize(v.place));
        }
        result
    }
    fn reserve_value(
        &mut self,
        n: NodeId,
        origin: LabelOrigin,
        ty: TypeId,
    ) -> Result<Value, ValidationError> {
        let shape = self.shape(ty)?;
        let slot = self.slot();
        self.emit(
            n,
            FlowInstruction::Reserve {
                slot,
                origin,
                shape,
            },
        );
        Ok(Value {
            place: Place::whole(slot),
            ty,
            owned: true,
        })
    }
    fn assignment_effect(
        &self,
        source: &Value,
        operator: ast::AssignmentOperatorKind,
    ) -> AssignmentEffect {
        if operator == ast::AssignmentOperatorKind::Temporary {
            AssignmentEffect::Temporary
        } else if self.scalar(source.ty) || !source.owned {
            AssignmentEffect::Definitive
        } else {
            AssignmentEffect::Produced
        }
    }
    fn finish_assignment_source(
        &mut self,
        n: NodeId,
        source: &Value,
        effect: AssignmentEffect,
        survivors: &[Place],
    ) {
        if source.owned && effect != AssignmentEffect::Temporary {
            self.emit(
                n,
                FlowInstruction::Finish {
                    slots: vec![source.place.slot],
                    survivors: survivors.to_vec(),
                },
            );
        }
    }
    fn initialize_binding(
        &mut self,
        name: &ast::Identifier,
        source: Value,
        operator: ast::AssignmentOperatorKind,
        source_node: NodeId,
        request: Option<&OwnershipScopeMutation>,
    ) -> Result<Place, ValidationError> {
        let n = id(name);
        let symbol = self.declared(n)?;
        let ty = self
            .context
            .and_then(|c| c.type_of_symbol(symbol))
            .or_else(|| self.program.type_of_symbol(symbol))
            .unwrap_or(source.ty);
        let ty = self.substitute(ty)?;
        let target = self.reserve_value(n, LabelOrigin::Binding(symbol), ty)?;
        let effect = self.assignment_effect(&source, operator);
        self.emit_assignment(
            n,
            source_node,
            n,
            target.place.clone(),
            &source,
            effect,
            false,
            request,
        )?;
        self.finish_assignment_source(n, &source, effect, std::slice::from_ref(&target.place));
        self.declare_place(symbol, target.place.clone());
        Ok(target.place)
    }
    fn body(&mut self, b: &ast::Block, return_tail: bool) -> Result<(), ValidationError> {
        let scope = self.opened(id(b))?;
        self.emit(id(b), FlowInstruction::EnterScope(scope));
        self.depth += 1;
        for s in &b.statements {
            if self.current.is_some() && self.program.is_active(id(s)) != Some(false) {
                self.statement(s)?;
            }
        }
        if self.current.is_some() {
            if let Some(e) = &b.tail {
                let v = if return_tail {
                    self.result_expr(e)?
                } else {
                    self.expr(e)?
                };
                if return_tail {
                    self.return_value(id(b), Some(v))?;
                } else if v.owned {
                    self.emit(id(b), FlowInstruction::Finalize(v.place));
                }
            }
        }
        if self.current.is_some() {
            self.emit(id(b), FlowInstruction::LeaveScope { carry: None });
        }
        self.depth -= 1;
        Ok(())
    }

    /// Forward only a direct result. Naming it first fixes the limit in this
    /// activation, even if a later assignment targets the result object.
    fn limit_received_result(&mut self, node: NodeId, place: Place) {
        if self.direct_result != Some(node) {
            self.emit(node, FlowInstruction::Limit(place));
        }
    }

    fn result_expr(&mut self, expr: &ast::Expression) -> Result<Value, ValidationError> {
        if self.caller_scoped {
            self.direct_expr(expr)
        } else {
            self.expr(expr)
        }
    }

    fn direct_expr(&mut self, expr: &ast::Expression) -> Result<Value, ValidationError> {
        let saved = self.direct_result;
        self.forwarded.insert(id(expr));
        self.direct_result = Some(id(expr));
        let result = self.expr(expr);
        self.direct_result = saved;
        result
    }

    fn return_value(&mut self, n: NodeId, v: Option<Value>) -> Result<(), ValidationError> {
        let v = if let Some(construction) = self.construction.clone() {
            if v.is_some() {
                return Err(gap("constructor cannot return an explicit value"));
            }
            self.emit(
                n,
                FlowInstruction::CompleteInitialization(construction.place.clone()),
            );
            Some(construction)
        } else if let Some(unit) = v
            .as_ref()
            .filter(|v| matches!(self.types.get(v.ty), Some(Type::Unit)))
        {
            // Evaluation has already happened. A unit return has no output
            // storage, just as on fallthrough or a bare return.
            self.read(n, unit);
            if unit.owned {
                self.emit(n, FlowInstruction::Finalize(unit.place.clone()));
            }
            None
        } else {
            v
        };
        let value = v
            .map(|v| {
                if self.scalar(v.ty) && v.place.path.is_empty() && self.constant_slots.contains(&v.place.slot) {
                    // A returned scalar constant produces independent owned
                    // storage. Ordinary owned inputs keep their temporary
                    // acquisition/return contract; this does not copy them.
                    self.bind(n, LabelOrigin::Temporary(n), ValueInit::Copy(v.place.clone()), v.ty)
                } else if v.owned && v.place.path.is_empty() {
                    v
                } else {
                    self.acquire(n, v, TEMP)
                }
            })
            .map(|v| v.place.slot);
        self.end(Terminator::Exit {
            unwind: self.depth,
            value,
        });
        Ok(())
    }
    fn record_place(&mut self, node: NodeId, place: &Place) {
        let places = self.places.entry(node).or_default();
        if !places.contains(place) {
            places.push(place.clone());
        }
    }

    /// Keep a declaration's exact place even after leaving its lexical
    /// environment. Only the live binding can grant access to this slot.
    fn declare_place(&mut self, symbol: SymbolId, place: Place) {
        if let Some(binding) = self.program.symbols().symbol(symbol) {
            self.record_place(binding.declaration, &place);
        }
        self.env.insert(symbol, place);
    }

    /// A scoped receipt or a successfully resolved independent location
    /// supplies the source for this transient bounded address.
    fn form_address(
        &mut self,
        n: NodeId,
        ty: TypeId,
        source: Place,
    ) -> Result<Value, ValidationError> {
        let shape = self.shape(ty)?;
        let output = self.slot();
        self.emit(
            n,
            FlowInstruction::AddressOf {
                source,
                output,
                origin: LabelOrigin::Temporary(n),
                shape,
            },
        );
        Ok(Value {
            place: Place::whole(output),
            ty,
            owned: true,
        })
    }

    fn open_address(
        &mut self,
        n: NodeId,
        binding: Place,
        ty: TypeId,
    ) -> Result<Value, ValidationError> {
        let shape = self.shape(ty)?;
        let output = self.slot();
        self.emit(
            n,
            FlowInstruction::ValueOf {
                binding,
                output,
                origin: LabelOrigin::Temporary(n),
                shape,
            },
        );
        Ok(Value {
            place: Place::whole(output),
            ty,
            owned: true,
        })
    }

    fn expr(&mut self, e: &ast::Expression) -> Result<Value, ValidationError> {
        let value = self.lower_expr(e)?;
        self.record_place(id(e), &value.place);
        Ok(value)
    }

    fn lower_expr(&mut self, e: &ast::Expression) -> Result<Value, ValidationError> {
        let n = id(e);
        let ty = self.ty(n)?;
        if let Some(mut query) = self
            .context
            .and_then(|c| c.expressions.layout_query(n))
            .or_else(|| self.program.expression_types().layout_query(n))
        {
            query.target = self.substitute(query.target)?;
            return Ok(self.bind(
                n,
                LabelOrigin::Temporary(n),
                ValueInit::Constant(ConstantValue {
                    origin: ConstantOrigin::TypeLayout(query),
                    ty,
                }),
                ty,
            ));
        }
        match e {
            ast::Expression::VariantTest(test) => self.variant_boolean(test, ty),
            ast::Expression::AddressOf(address) => {
                if address.location_only {
                    return Err(ValidationError::InvalidAddressOrigin);
                }
                let source = self.expr(&address.source)?;
                let receipt = self.acquire(n, source, TEMP);
                let binding = self.form_address(n, ty, receipt.place.clone())?;
                self.emit(
                    n,
                    FlowInstruction::BindAddress {
                        binding: binding.place.clone(),
                        receipt: receipt.place,
                    },
                );
                self.emit(n, FlowInstruction::Limit(binding.place.clone()));
                Ok(binding)
            }
            ast::Expression::ValueOf(value) => {
                let binding = self.expr(&value.address)?;
                self.open_address(n, binding.place, ty)
            }
            ast::Expression::TypeLayout(_) => Err(gap("missing saved layout query")),
            ast::Expression::Await(a) => self.await_value(a),
            ast::Expression::Literal(ast::Literal::Boolean(b)) => {
                let shape = self.shape(ty)?;
                Ok(self.bind(
                    n,
                    LabelOrigin::Temporary(n),
                    ValueInit::Boolean(shape, b.value),
                    ty,
                ))
            }
            ast::Expression::Unit(_) | ast::Expression::Literal(_) => self.fresh(n, ty),
            ast::Expression::Name(_) | ast::Expression::SelfValue(_) => {
                let symbol = self.name_symbol(n)?;
                if let Some(place) = self.env.get(&symbol) {
                    Ok(Value {
                        place: place.clone(),
                        ty,
                        owned: false,
                    })
                } else if self
                    .program
                    .symbols()
                    .symbol(symbol)
                    .is_some_and(|s| s.kind == crate::symbol::SymbolKind::Constant)
                {
                    let owner = self
                        .context
                        .and_then(|c| c.callables.static_path(n))
                        .or_else(|| self.program.callable_types().static_path(n))
                        .map(|p| p.owner)
                        .or_else(|| match e {
                            ast::Expression::Name(name) => name
                                .path
                                .segments
                                .iter()
                                .rev()
                                .nth(1)
                                .and_then(|s| self.program.generics().application(id(s)))
                                .map(|a| a.ty),
                            _ => None,
                        });
                    let origin = if let Some(owner) = owner {
                        let owner = self.substitute(owner)?;
                        if matches!(self.types.get(owner),Some(Type::Struct { arguments, .. }) if !arguments.is_empty())
                        {
                            ConstantOrigin::SpecializedSymbol { symbol, owner }
                        } else {
                            ConstantOrigin::Symbol(symbol)
                        }
                    } else {
                        ConstantOrigin::Symbol(symbol)
                    };
                    Ok(self.bind(
                        n,
                        LabelOrigin::Temporary(n),
                        ValueInit::Constant(ConstantValue { origin, ty }),
                        ty,
                    ))
                } else if matches!(self.types.get(ty), Some(Type::Callable(_))) {
                    self.fresh(n, ty)
                } else if self
                    .program
                    .symbols()
                    .symbol(symbol)
                    .is_some_and(|s| s.kind == crate::symbol::SymbolKind::Variant)
                {
                    let value = self.fresh(n, ty)?;
                    if self.types.is_scoped(ty) {
                        self.limit_received_result(n, value.place.clone());
                    }
                    self.emit(
                        n,
                        FlowInstruction::RestrictAlternatives {
                            source: value.place.clone(),
                            allowed: std::collections::BTreeSet::from([symbol]),
                        },
                    );
                    Ok(value)
                } else {
                    Err(gap("missing resolved runtime binding"))
                }
            }
            ast::Expression::Unary(u) => {
                let v = self.expr(&u.operand)?;
                self.read(n, &v);
                if v.owned {
                    self.emit(n, FlowInstruction::Finalize(v.place));
                }
                self.fresh(n, ty)
            }
            ast::Expression::Binary(b) => {
                let left = self.expr(&b.left)?;
                // Only plain places can be loaded together without changing
                // evaluation order. Compute carries both reads to the consumer.
                fn direct(e: &ast::Expression) -> bool {
                    match e {
                        ast::Expression::Name(_) | ast::Expression::SelfValue(_) => true,
                        ast::Expression::FieldAccess(f) => direct(&f.receiver),
                        _ => false,
                    }
                }
                if ScalarComputation::integer_comparison(b.operator.kind).is_some()
                    && matches!(self.types.get(left.ty), Some(Type::Builtin(k)) if types::operations::integer(*k))
                    && direct(&b.left)
                    && direct(&b.right)
                    && !left.owned
                {
                    let right = self.expr(&b.right)?;
                    let value = self.compute(
                        n,
                        b.operator.kind,
                        [
                            ScalarOperand::Place(left.place),
                            ScalarOperand::Place(right.place.clone()),
                        ],
                        left.ty,
                        ty,
                    )?;
                    if right.owned {
                        self.emit(n, FlowInstruction::Finalize(right.place));
                    }
                    return Ok(value);
                }
                self.read(n, &left);
                if matches!(
                    b.operator.kind,
                    ast::BinaryOperatorKind::LogicalAnd | ast::BinaryOperatorKind::LogicalOr
                ) {
                    let rhs = self.block(n);
                    let join = self.block(n);
                    let (yes, no) = if b.operator.kind == ast::BinaryOperatorKind::LogicalAnd {
                        (rhs, join)
                    } else {
                        (join, rhs)
                    };
                    self.end(Terminator::TestBoolean {
                        source: left.place.clone(),
                        yes: Edge::direct(yes),
                        no: Edge::direct(no),
                    });
                    self.current = Some(rhs);
                    let right = self.expr(&b.right)?;
                    self.read(n, &right);
                    if right.owned {
                        self.emit(n, FlowInstruction::Finalize(right.place));
                    }
                    self.end(Terminator::Jump(Edge::direct(join)));
                    self.current = Some(join);
                } else {
                    let right = self.expr(&b.right)?;
                    self.read(n, &right);
                    if right.owned {
                        self.emit(n, FlowInstruction::Finalize(right.place));
                    }
                }
                if left.owned {
                    self.emit(n, FlowInstruction::Finalize(left.place));
                }
                // Evaluate both operands first. A usize cannot be below a
                // fixed zero extent. Publish the proven Boolean so every
                // flow consumer sees the same unreachable edge.
                if matches!(
                    self.types.get(left.ty),
                    Some(Type::Builtin(ast::BuiltinTypeKind::Usize))
                ) && matches!(
                    b.operator.kind,
                    ast::BinaryOperatorKind::GreaterOrEqual | ast::BinaryOperatorKind::LessThan
                ) && let Some(query) = self
                    .context
                    .map(|c| &c.calls)
                    .unwrap_or_else(|| self.program.call_types())
                    .sequence_query(id(&*b.right))
                    && matches!(
                        query.kind,
                        types::SequenceQueryKind::Length | types::SequenceQueryKind::Capacity
                    )
                    && matches!(self.types.get(query.owner), Some(Type::Array(_, 0)))
                {
                    let shape = self.shape(ty)?;
                    let known = b.operator.kind == ast::BinaryOperatorKind::GreaterOrEqual;
                    return Ok(self.bind(
                        n,
                        LabelOrigin::Temporary(n),
                        ValueInit::Boolean(shape, known),
                        ty,
                    ));
                }
                self.fresh(n, ty)
            }
            ast::Expression::Array(array) => {
                let Some(Type::Array(_, length)) = self.types.get(ty).cloned() else {
                    return Err(gap("missing fixed array type"));
                };
                let mut components = BTreeMap::new();
                self.shape(ty)?;
                // Each evaluation gets its own flow slots and construction.
                for i in 0..length {
                    let e = &array.elements[if array.repeat.is_some() {
                        0
                    } else {
                        i as usize
                    }];
                    let value = self.expr(e)?;
                    // A fresh literal already is an independent owned slot.
                    // Copy scalar places and scalar call results as usual.
                    let item = if value.owned
                        && matches!(e, ast::Expression::Literal(_) | ast::Expression::Unit(_))
                    {
                        value
                    } else if self.scalar(value.ty) || value.owned {
                        self.initialized(id(e), value)
                    } else {
                        self.acquire(
                            id(e),
                            value,
                            ParameterContract {
                                retain: true,
                                ..TEMP
                            },
                        )
                    };
                    components.insert(Component::Index(i), item.place);
                }
                Ok(self.bind(
                    n,
                    LabelOrigin::Temporary(n),
                    ValueInit::Aggregate { ty, components },
                    ty,
                ))
            }
            ast::Expression::Tuple(t) => {
                let mut components = BTreeMap::new();
                for (i, e) in t.elements.iter().enumerate() {
                    let v = self.expr(e)?;
                    let v = self.initialized(id(e), v);
                    components.insert(Component::Index(i as u64), v.place);
                }
                Ok(self.bind(
                    n,
                    LabelOrigin::Temporary(n),
                    ValueInit::Aggregate { ty, components },
                    ty,
                ))
            }
            ast::Expression::FieldAccess(f) => {
                let receiver = self.expr(&f.receiver)?;
                let member = self
                    .context
                    .and_then(|c| c.members.get(n))
                    .or_else(|| self.program.member_types().get(n))
                    .ok_or_else(|| gap("missing saved member"))?;
                if member.kind == types::MemberKind::Method {
                    let p = member
                        .signature
                        .as_ref()
                        .and_then(|s| s.receiver.as_ref())
                        .ok_or_else(|| gap("static method has no captured receiver"))?;
                    let captured = self.acquire(n, receiver, p.contract);
                    return Ok(self.bind(
                        n,
                        LabelOrigin::Temporary(n),
                        ValueInit::Aggregate {
                            ty,
                            components: BTreeMap::from([(
                                Component::Field(p.symbol),
                                captured.place,
                            )]),
                        },
                        ty,
                    ));
                }
                let shape = self.shape(receiver.ty)?;
                self.emit(
                    n,
                    FlowInstruction::Expand {
                        source: receiver.place.clone(),
                        shape,
                    },
                );
                Ok(Value {
                    place: receiver.place.component(Component::Field(member.symbol)),
                    ty,
                    owned: false,
                })
            }
            ast::Expression::Call(c) => self.call(c),
            ast::Expression::Question(q) => self.question(q),
            ast::Expression::Index(i) => self.index(i),
            ast::Expression::Narrow(expr) => {
                let path = self
                    .context
                    .and_then(|ctx| ctx.values.narrow_path(n))
                    .or_else(|| self.program.value_types().narrow_path(n))
                    .ok_or_else(|| gap("missing checked descriptor path"))?
                    .iter()
                    .copied()
                    .map(Component::Field)
                    .collect();
                // Only the interval acquires storage. The root is identity
                // evidence already checked by the type pass.
                let ast::Expression::RangeAccess(range) = &*expr.interval else {
                    return Err(gap("missing interval operand"));
                };
                let descriptor = NarrowDescriptor {
                    path,
                    shape: self.shape(ty)?,
                    receipt: self.slot(),
                };
                self.lower_interval(n, &range.call, Some(Box::new(descriptor)))
            }
            ast::Expression::RangeAccess(range) => self.call(&range.call),
            ast::Expression::Closure(block) if block.deferred => {
                let mut operands = Vec::new();
                for symbol in super::shapes::closure_captures(self.program, n) {
                    let place = self
                        .env
                        .get(&symbol)
                        .cloned()
                        .ok_or_else(|| gap("missing block capture"))?;
                    let t = self
                        .context
                        .and_then(|c| c.type_of_symbol(symbol))
                        .or_else(|| self.program.type_of_symbol(symbol))
                        .ok_or_else(|| gap("untyped block capture"))?;
                    let ty = self.substitute(t)?;
                    let value = Value {
                        place,
                        ty,
                        owned: false,
                    };
                    let capture = if self.scalar(ty) {
                        self.initialized(n, value)
                    } else {
                        self.acquire(
                            n,
                            value,
                            ParameterContract {
                                retain: true,
                                send: true,
                                read: false,
                            },
                        )
                    };
                    operands.push(capture.place);
                }
                let output = self.slot();
                self.emit(
                    n,
                    FlowInstruction::Capture {
                        ty,
                        operands,
                        output,
                        origin: LabelOrigin::Temporary(n),
                    },
                );
                Ok(Value {
                    place: Place::whole(output),
                    ty,
                    owned: true,
                })
            }
            ast::Expression::Closure(_) => {
                let mut components = BTreeMap::new();
                for s in super::shapes::closure_captures(self.program, n) {
                    let place = self
                        .env
                        .get(&s)
                        .cloned()
                        .ok_or_else(|| gap("capture has no active lexical slot"))?;
                    let t = self
                        .context
                        .and_then(|c| c.type_of_symbol(s))
                        .or_else(|| self.program.type_of_symbol(s))
                        .ok_or_else(|| gap("capture type missing"))?;
                    let t = self.substitute(t)?;
                    let v = self.initialized(
                        n,
                        Value {
                            place,
                            ty: t,
                            owned: false,
                        },
                    );
                    components.insert(Component::Field(s), v.place);
                }
                Ok(self.bind(
                    n,
                    LabelOrigin::Temporary(n),
                    ValueInit::Aggregate { ty, components },
                    ty,
                ))
            }
        }
    }
    /// Evaluate the receiver once, then apply the saved protocol calls in
    /// order. Primitive sequence methods share this path with user methods.
    fn method_receiver(&mut self, f: &ast::FieldAccessExpression) -> Result<Value, ValidationError> {
        let mut v = self.expr(&f.receiver)?;
        let chain = self
            .context
            .map(|c| &c.members)
            .unwrap_or_else(|| self.program.member_types())
            .dereferences(id(f))
            .to_vec();
        for step in chain {
            v = self.invoke_receiver(id(f), &step, v, TEMP)?;
        }
        Ok(v)
    }

    fn invoke_receiver(
        &mut self,
        n: NodeId,
        step: &types::CallTyping,
        source: Value,
        contract: ParameterContract,
    ) -> Result<Value, ValidationError> {
        let mut finish = vec![];
        if source.owned {
            finish.push(source.place.slot);
        }
        let input = self.acquire(n, source, contract);
        finish.push(input.place.slot);
        let target = self.substitute(step.return_type)?;
        self.invoke_typed(n, step, vec![input.place], finish, None, target)
    }

    fn array_factory(&self, n: NodeId) -> Option<types::CallTyping> {
        self.context
            .map(|c| &c.members)
            .unwrap_or_else(|| self.program.member_types())
            .array_iters
            .get(&n)
            .cloned()
    }

    fn call(&mut self, c: &ast::CallExpression) -> Result<Value, ValidationError> {
        let n = id(c);
        if let ast::Expression::FieldAccess(field) = &*c.callee
            && let Some(factory) = self.array_factory(id(field))
        {
            let source = self.method_receiver(field)?;
            return self.invoke_receiver(n, &factory, source, factory.contracts[0]);
        }
        if let Some(&future) = self
            .context
            .and_then(|ctx| ctx.calls.joins.get(&n))
            .or_else(|| self.program.call_types().joins.get(&n))
        {
            let ast::Expression::FieldAccess(field) = &*c.callee else {
                return Err(gap("missing future receiver"));
            };
            return self.consume_future(n, &field.receiver, future, false);
        }
        if let Some(allocation) = self
            .context
            .and_then(|ctx| ctx.calls.allocations.get(&n))
            .or_else(|| self.program.call_types().allocations.get(&n))
            .cloned()
        {
            return self.independent(c, &allocation);
        }
        if let Some(construction) = self
            .context
            .and_then(|ctx| ctx.calls.construction.get(&n))
            .or_else(|| self.program.call_types().construction.get(&n))
            .cloned()
        {
            return self.storage_construction(c, &construction);
        }
        if let Some(query) = self
            .context
            .and_then(|ctx| ctx.calls.sequence_query(n))
            .or_else(|| self.program.call_types().sequence_query(n))
            .cloned()
        {
            return self.sequence_query(c, query.kind);
        }
        if self
            .context
            .and_then(|ctx| ctx.calls.sequence_push(n))
            .or_else(|| self.program.call_types().sequence_push(n))
            .is_some()
        {
            return self.sequence_push(c);
        }
        if self
            .context
            .and_then(|ctx| ctx.calls.byte_range(n))
            .or_else(|| self.program.call_types().byte_range(n))
            .is_some()
        {
            return self.byte_range(c);
        }
        let saved = self
            .context
            .and_then(|t| t.calls.get(n))
            .or_else(|| self.program.call_types().get(n))
            .cloned()
            .ok_or_else(|| gap("missing saved call typing"))?;
        if let [ty] = saved.parameters.as_slice()
            && matches!(self.types.get(*ty), Some(Type::Future(_)))
            && let ast::Expression::Name(name) = &*c.callee
            && self.symbol(id(name)).ok()
                == self
                    .program
                    .signature_of(saved.declaration)
                    .map(|s| s.symbol)
            && self
                .program
                .body_types()
                .specialized(saved.declaration, &saved.substitution)
                .and_then(|body| body.forwarded_join)
                == Some(*ty)
        {
            return self.consume_future(n, &c.arguments[0].value, *ty, false);
        }
        let mut arguments = vec![];
        let mut cleanup = vec![];
        let mut descriptor = None;
        let sig = self.program.signature_of(saved.declaration);
        let callee_ty = self.ty(id(&*c.callee))?;
        let contracts = match self.types.get(callee_ty) {
            Some(Type::Callable(c)) => c.contracts.clone(),
            _ => vec![],
        };
        if let (Some(sig), ast::Expression::FieldAccess(f)) = (sig, &*c.callee) {
            if let Some(receiver) = &sig.receiver {
                let v = self.method_receiver(f)?;
                if v.owned {
                    cleanup.push(v.place.slot);
                }
                let selected = self
                    .context
                    .and_then(|c| c.members.get(id(f)))
                    .or_else(|| self.program.member_types().get(id(f)))
                    .and_then(|m| m.signature.as_ref())
                    .and_then(|s| s.receiver.as_ref())
                    .and_then(|r| r.ty.type_id());
                let expected =
                    self.substitute(selected.unwrap_or(receiver.ty.type_id().unwrap()))?;
                let v = if expected != v.ty
                    && matches!(self.types.get(expected), Some(Type::Partial { .. }))
                {
                    let shape = self.shape(expected)?;
                    self.bind(
                        n,
                        LabelOrigin::Temporary(n),
                        ValueInit::View {
                            source: v.place,
                            shape,
                            read: receiver.contract.read,
                        },
                        expected,
                    )
                } else {
                    self.acquire(n, v, receiver.contract)
                };
                cleanup.push(v.place.slot);
                arguments.push(v.place);
            }
        } else {
            let target = self.expr(&c.callee)?;
            if self
                .program
                .node(saved.declaration)
                .is_some_and(|c| c.as_any().is::<ast::ClosureExpression>())
            {
                if target.owned {
                    cleanup.push(target.place.slot);
                }
                let v = self.acquire(n, target, TEMP);
                cleanup.push(v.place.slot);
                descriptor = Some(v.place);
            } else if let Some(receiver) = sig.and_then(|s| s.receiver.as_ref()) {
                let borrowed = self.acquire(n, target, TEMP);
                cleanup.push(borrowed.place.slot);
                let receiver_ty = self.substitute(receiver.ty.type_id().unwrap())?;
                let v = self.acquire(
                    n,
                    Value {
                        place: borrowed.place.component(Component::Field(receiver.symbol)),
                        ty: receiver_ty,
                        owned: false,
                    },
                    receiver.contract,
                );
                cleanup.push(v.place.slot);
                arguments.push(v.place);
            } else if target.owned {
                self.emit(n, FlowInstruction::Finalize(target.place));
            }
        }
        let ty = self.ty(n)?;
        let fields =
            self.lower_call_arguments(c, &saved, &contracts, ty, &mut arguments, &mut cleanup)?;
        let result = self.invoke_typed(n, &saved, arguments, cleanup, descriptor, ty)?;
        self.limit_result_fields(n, &result, fields);
        Ok(result)
    }

    fn lower_call_arguments(
        &mut self,
        c: &ast::CallExpression,
        saved: &types::CallTyping,
        contracts: &[ParameterContract],
        ty: TypeId,
        arguments: &mut Vec<Place>,
        cleanup: &mut Vec<SlotId>,
    ) -> Result<Vec<(Component, TypeId)>, ValidationError> {
        // A directly initialized address field is scoped at the constructor
        // call even when the holder has no explicit qualifier. A retained
        // nested holder keeps its earlier limit instead.
        let mut address_fields = vec![];
        let constructor = self
            .program
            .signatures()
            .constructor_at(saved.declaration)
            .is_some();
        let returned_constructor = constructor && self.direct_result == Some(id(c));
        if constructor {
            if self.shapes.get(ty).is_none() {
                self.shape(ty)?;
            }
            let shape = self
                .shapes
                .get(ty)
                .ok_or_else(|| gap("missing constructor shape"))?;
            for (&field, child) in &shape.children {
                if let Some(Type::Address(target) | Type::UnsafeAddress(target)) =
                    self.types.get(child.ty)
                {
                    address_fields.push((field, *target));
                }
            }
        }
        let sig = self.program.signature_of(saved.declaration);
        for (i, arg) in c.arguments.iter().enumerate() {
            let contract = sig
                .and_then(|s| s.parameters.get(i))
                .map(|p| p.contract)
                .or_else(|| contracts.get(i).copied())
                .unwrap_or(TEMP);
            // Forward only the direct expression. A prior binding already
            // carries its own limit and cannot be promoted by this constructor.
            let direct_child = returned_constructor && contract.retain;
            let v = if direct_child {
                self.direct_expr(&arg.value)?
            } else {
                self.expr(&arg.value)?
            };
            if v.owned {
                cleanup.push(v.place.slot);
            }
            let expected = self.substitute(saved.parameters[i])?;
            if !contract.retain
                && address_fields.iter().any(|&(_, target)| target == expected)
                && self
                    .program
                    .signature_of(saved.declaration)
                    .is_some_and(|sig| {
                        sig.return_contract
                            .alternatives
                            .iter()
                            .flatten()
                            .any(|s| s.parameter == i)
                    })
            {
                self.emit(
                    id(arg),
                    FlowInstruction::CheckTemporarySource(v.place.clone()),
                );
            }
            let v = self.call_argument(id(arg), v, expected, contract)?;
            cleanup.push(v.place.slot);
            arguments.push(v.place);
        }
        Ok(address_fields)
    }

    fn limit_result_fields(
        &mut self,
        n: NodeId,
        result: &Value,
        address_fields: Vec<(Component, TypeId)>,
    ) {
        for (field, _) in address_fields {
            self.limit_received_result(n, result.place.component(field));
        }
    }

    fn call_argument(
        &mut self,
        n: NodeId,
        value: Value,
        expected: TypeId,
        contract: ParameterContract,
    ) -> Result<Value, ValidationError> {
        if expected != value.ty && matches!(self.types.get(expected), Some(Type::Partial { .. })) {
            if contract.retain {
                return Err(gap("retain cannot be applied to an acquisition view"));
            }
            let shape = self.shape(expected)?;
            Ok(self.bind(
                n,
                LabelOrigin::Temporary(n),
                ValueInit::View {
                    source: value.place,
                    shape,
                    read: contract.read,
                },
                expected,
            ))
        } else {
            Ok(self.acquire(n, value, contract))
        }
    }
    fn invoke_typed(
        &mut self,
        n: NodeId,
        saved: &types::CallTyping,
        arguments: Vec<Place>,
        cleanup: Vec<SlotId>,
        descriptor: Option<Place>,
        ty: TypeId,
    ) -> Result<Value, ValidationError> {
        let sig = self.program.signature_of(saved.declaration);
        let mut bindings = vec![];
        for (s, t) in saved.substitution.iter() {
            bindings.push((s, self.substitute(t)?));
        }
        bindings.sort_by_key(|x| x.0);
        let key = super::effects::callable_key(self.program, saved.declaration, bindings);
        let output = self.slot();
        if sig.is_some_and(|signature| signature.is_async) {
            if descriptor.is_some() {
                return Err(gap(
                    "async closure descriptors require a generated interface",
                ));
            }
            self.emit(
                n,
                FlowInstruction::Capture {
                    ty,
                    operands: arguments,
                    output,
                    origin: LabelOrigin::Temporary(n),
                },
            );
            self.emit(
                n,
                FlowInstruction::Finish {
                    slots: cleanup,
                    survivors: vec![Place::whole(output)],
                },
            );
        } else {
            let mut arguments = arguments;
            let mut cleanup = cleanup;
            let consumed = if let Some(signature) = sig.filter(|s| s.drops) {
                let owner = arguments[0].clone();
                cleanup.retain(|&slot| slot != owner.slot);
                let contract = signature.receiver.as_ref().unwrap().contract;
                let slot = self.slot();
                self.emit(
                    n,
                    FlowInstruction::Bind {
                        slot,
                        origin: LabelOrigin::Temporary(n),
                        value: ValueInit::Acquire {
                            source: owner.clone(),
                            contract: ParameterContract {
                                retain: false,
                                ..contract
                            },
                        },
                    },
                );
                arguments[0] = Place::whole(slot);
                cleanup.push(slot);
                Some(owner)
            } else {
                None
            };
            self.emit(
                n,
                FlowInstruction::Invoke {
                    callee: key,
                    arguments,
                    descriptor,
                    output,
                    cleanup,
                },
            );
            if let Some(owner) = consumed {
                self.emit(n, FlowInstruction::Finalize(owner));
            }
        }
        let scoped_call = !sig.is_some_and(|s| s.is_async)
            && saved
                .return_contract
                .as_ref()
                .is_some_and(|c| c.caller_scoped);
        let scoped_construction = self.types.is_scoped(ty)
            && self.program.node(saved.declaration).is_some_and(|node| {
                node.as_any().is::<ast::ConstructorDefinition>()
                    || node.as_any().is::<ast::EnumVariant>()
            });
        if scoped_call || scoped_construction {
            self.limit_received_result(n, Place::whole(output));
        }
        Ok(Value {
            place: Place::whole(output),
            ty,
            owned: true,
        })
    }
    fn statement(&mut self, s: &ast::Statement) -> Result<(), ValidationError> {
        let n = id(s);
        match s {
            ast::Statement::Variable(v) => {
                let typed = self
                    .context
                    .and_then(|c| c.values.initialization(n))
                    .or_else(|| self.program.value_types().initialization(n))
                    .ok_or_else(|| gap("missing saved initialization typing"))?;
                let operator = typed.operator;
                let request = v.scope_mutation();
                let source = self.expr(&v.initializer)?;
                match &v.binding {
                    ast::Binding::Name(name) => {
                        self.initialize_binding(
                            name,
                            source,
                            operator,
                            id(&v.initializer),
                            request.as_ref(),
                        )?;
                    }
                    ast::Binding::Tuple(tuple) => {
                        // The saved tuple shape resolves the aggregate request
                        // into exact component operands before RHS preparation.
                        // Each selected source/receiver below is already bound;
                        // do not pass an unresolved whole-tuple request as if it
                        // described one of those individual bindings.
                        let ty = source.ty;
                        let Some(Type::Tuple(elements)) = self.types.get(ty).cloned() else {
                            return Err(gap("missing tuple initialization shape"));
                        };
                        if operator == ast::AssignmentOperatorKind::Temporary {
                            self.emit(
                                n,
                                FlowInstruction::CheckTemporarySource(source.place.clone()),
                            );
                            let source = self.acquire(n, source, TEMP);
                            for (i, name) in tuple.names.iter().enumerate() {
                                let selected = Value {
                                    place: source.place.component(Component::Index(i as u64)),
                                    ty: elements[i],
                                    owned: false,
                                };
                                self.initialize_binding(
                                    name,
                                    selected,
                                    operator,
                                    id(&v.initializer),
                                    None,
                                )?;
                            }
                        } else {
                            let bundle = self.reserve_value(n, LabelOrigin::Temporary(n), ty)?;
                            let effect = self.assignment_effect(&source, operator);
                            self.emit_assignment(
                                n,
                                id(&v.initializer),
                                n,
                                bundle.place.clone(),
                                &source,
                                effect,
                                false,
                                None,
                            )?;
                            self.finish_assignment_source(
                                n,
                                &source,
                                effect,
                                &[bundle.place.clone()],
                            );
                            let mut components = vec![];
                            let mut parts = vec![];
                            for (i, &ty) in elements.iter().enumerate() {
                                let slot = self.slot();
                                components.push((
                                    Component::Index(i as u64),
                                    slot,
                                    LabelOrigin::Temporary(n),
                                ));
                                parts.push(Value {
                                    place: Place::whole(slot),
                                    ty,
                                    owned: true,
                                });
                            }
                            self.emit(
                                n,
                                FlowInstruction::Unpack {
                                    source: bundle.place.clone(),
                                    components,
                                    scoped_binding: false,
                                },
                            );
                            let mut survivors = vec![];
                            for (name, part) in tuple.names.iter().zip(parts) {
                                survivors.push(self.initialize_binding(
                                    name,
                                    part,
                                    operator,
                                    id(&v.initializer),
                                    None,
                                )?);
                            }
                            self.emit(
                                n,
                                FlowInstruction::Finish {
                                    slots: vec![bundle.place.slot],
                                    survivors,
                                },
                            );
                        }
                    }
                }
            }
            ast::Statement::Yield(_) => self.emit(n, FlowInstruction::Suspend),
            ast::Statement::Expression(e) => {
                let v = self.expr(&e.expression)?;
                self.read(n, &v);
                if v.owned {
                    self.emit(n, FlowInstruction::Finalize(v.place));
                }
            }
            ast::Statement::Block(b) => self.body(b, false)?,
            ast::Statement::Return(r) => {
                let value = r.value.as_ref().map(|e| self.result_expr(e)).transpose()?;
                self.return_value(n, value)?;
            }
            ast::Statement::Guarantee(g) => {
                let failure = self.block(n);
                let continuation = self.block(n);
                self.branch_expression(&g.condition, continuation, failure)?;
                self.current = Some(failure);
                self.end(Terminator::GuaranteeFailed {
                    condition: id(&g.condition),
                    span: g.span,
                    continuation,
                });
                self.current = Some(continuation);
            }
            ast::Statement::If(i) => self.if_instruction(i)?,
            ast::Statement::Match(m) => self.match_instruction(m)?,
            ast::Statement::With(w) => self.with_instruction(w)?,
            ast::Statement::While(w) => {
                if let ast::Condition::Decompose(c) = &w.condition {
                    return self.decomposition(c, &w.body, None, true);
                }
                if let ast::Condition::Let(c) = &w.condition {
                    return self.while_let(w, c);
                }
                let header = self.block(n);
                let body = self.block(n);
                let end = self.block(n);
                self.end(Terminator::Jump(Edge::direct(header)));
                self.current = Some(header);
                self.branch(&w.condition, body, end)?;
                self.loops.push(LoopTarget {
                    next: header,
                    end,
                    depth: self.depth,
                });
                self.current = Some(body);
                self.body(&w.body, false)?;
                self.end(Terminator::Jump(Edge::direct(header)));
                self.loops.pop();
                self.current = Some(end);
            }
            ast::Statement::Loop(l) => {
                let header = self.block(n);
                let end = self.block(n);
                self.end(Terminator::Jump(Edge::direct(header)));
                self.loops.push(LoopTarget {
                    next: header,
                    end,
                    depth: self.depth,
                });
                self.current = Some(header);
                self.body(&l.body, false)?;
                self.end(Terminator::Jump(Edge::direct(header)));
                self.loops.pop();
                self.current = Some(end);
            }
            ast::Statement::For(f) => self.for_instruction(f)?,
            ast::Statement::Break(_) | ast::Statement::Continue(_) => {
                let target = *self
                    .loops
                    .last()
                    .ok_or_else(|| gap("control exit outside loop"))?;
                self.end(Terminator::Jump(Edge {
                    target: if matches!(s, ast::Statement::Break(_)) {
                        target.end
                    } else {
                        target.next
                    },
                    unwind: self.depth - target.depth,
                    carry: None,
                }));
            }
            ast::Statement::Assignment(a) => {
                let (target, target_temporaries) = self.place(&a.target)?;
                let ty = self
                    .context
                    .and_then(|c| c.values.assignment(n))
                    .or_else(|| self.program.value_types().assignment(n))
                    .map(|t| t.target)
                    .ok_or_else(|| gap("missing saved assignment typing"))?;
                let ty = self.substitute(ty)?;
                // A direct field initializer installs the constructor's
                // existing parameter receipt in the caller-created result.
                // A local address has its own, shorter activation instead.
                let (value, receipt) = if matches!(
                    self.types.get(ty),
                    Some(Type::Address(_) | Type::UnsafeAddress(_))
                ) {
                    let Some(owner) = &self.construction else {
                        return Err(ValidationError::ImmutableAddress);
                    };
                    if target.slot != owner.place.slot || target.path.len() != 1 {
                        return Err(ValidationError::InvalidAddressOrigin);
                    }
                    let expr = id(&a.value);
                    let ty = self.ty(expr)?;
                    if let ast::Expression::AddressOf(address) = &a.value {
                        let source = self.expr(&address.source)?;
                        let value = self.form_address(expr, ty, source.place.clone())?;
                        self.record_place(expr, &value.place);
                        (value, Some(source.place))
                    } else if matches!(self.types.get(ty), Some(Type::UnsafeAddress(_))) {
                        // A location duplicate has no receipt. The constructor's
                        // inherits clause keeps the original mask alive.
                        let source = self.expr(&a.value)?;
                        (self.form_address(expr, ty, source.place)?, None)
                    } else {
                        return Err(ValidationError::InvalidAddressOrigin);
                    }
                } else if self
                    .construction
                    .as_ref()
                    .is_some_and(|owner| owner.place.slot == target.slot)
                    && matches!(
                        target.path.as_slice(),
                        [Projection::Static(Component::Field(_))]
                    )
                    && a.operator.kind == ast::AssignmentOperatorKind::Assign
                {
                    (self.direct_expr(&a.value)?, None)
                } else {
                    (self.expr(&a.value)?, None)
                };
                let value = if !matches!(
                    a.operator.kind,
                    ast::AssignmentOperatorKind::Assign | ast::AssignmentOperatorKind::Temporary
                ) {
                    self.emit(
                        n,
                        FlowInstruction::Access {
                            source: target.clone(),
                            write: false,
                        },
                    );
                    self.read(n, &value);
                    if value.owned {
                        self.emit(n, FlowInstruction::Finalize(value.place));
                    }
                    self.fresh(n, ty)?
                } else {
                    value
                };
                let effect = self.assignment_effect(&value, a.operator.kind);
                let acquired = target.path.is_empty() && target_temporaries.contains(&target.slot);
                let source_node = if matches!(
                    a.operator.kind,
                    ast::AssignmentOperatorKind::Assign | ast::AssignmentOperatorKind::Temporary
                ) {
                    id(&a.value)
                } else {
                    n
                };
                self.emit_assignment(
                    n,
                    source_node,
                    id(&a.target),
                    target.clone(),
                    &value,
                    effect,
                    acquired,
                    a.scope_mutation().as_ref(),
                )?;
                self.finish_assignment_source(
                    n,
                    &value,
                    effect,
                    if acquired {
                        &[]
                    } else {
                        std::slice::from_ref(&target)
                    },
                );
                self.emit(
                    n,
                    FlowInstruction::Finish {
                        slots: target_temporaries,
                        survivors: vec![],
                    },
                );
                if let Some(receipt) = receipt {
                    self.emit(
                        n,
                        FlowInstruction::BindAddress {
                            binding: target.clone(),
                            receipt,
                        },
                    );
                }
                self.emit(n, FlowInstruction::FinishProjection(target));
            }
            ast::Statement::Conditional(c) => {
                for s in &c.statements {
                    if self.program.is_active(id(s)) != Some(false) {
                        self.statement(s)?;
                    }
                }
            }
            ast::Statement::Struct(_) | ast::Statement::Enum(_) => {}
            ast::Statement::Unchecked(u) => self.body(&u.body, false)?,
            ast::Statement::Native(native) => {
                let mut operands = vec![];
                for part in &native.parts {
                    if let ast::NativePart::Operand(value) = part {
                        operands.push(self.expr(value)?.place);
                    }
                }
                self.emit(n, FlowInstruction::OpaqueEffect { operands });
            }
        }
        Ok(())
    }
    fn branch(
        &mut self,
        c: &ast::Condition,
        yes: BlockId,
        no: BlockId,
    ) -> Result<(), ValidationError> {
        let ast::Condition::Expression(e) = c else {
            return Err(gap("let condition requires alternative payload projection"));
        };
        self.branch_expression(e, yes, no)
    }

    /// Keep each test on its actual short-circuit path. A guarantee has
    /// one success continuation, even when several leaves can reach it.
    fn branch_expression(
        &mut self,
        e: &ast::Expression,
        yes: BlockId,
        no: BlockId,
    ) -> Result<(), ValidationError> {
        use ast::BinaryOperatorKind::{LogicalAnd, LogicalOr};
        match e {
            ast::Expression::VariantTest(test) => self.variant_branch(test, yes, no),
            ast::Expression::Unary(u) if u.operator.kind == ast::UnaryOperatorKind::LogicalNot => {
                self.branch_expression(&u.operand, no, yes)
            }
            ast::Expression::Binary(b) if matches!(b.operator.kind, LogicalAnd | LogicalOr) => {
                let rhs = self.block(id(&*b.right));
                if b.operator.kind == LogicalAnd {
                    self.branch_expression(&b.left, rhs, no)?;
                } else {
                    self.branch_expression(&b.left, yes, rhs)?;
                }
                self.current = Some(rhs);
                self.branch_expression(&b.right, yes, no)
            }
            _ => self.branch_test(e, yes, no),
        }
    }

    fn branch_test(
        &mut self,
        e: &ast::Expression,
        yes: BlockId,
        no: BlockId,
    ) -> Result<(), ValidationError> {
        let n = id(e);
        // Finalize the Boolean test on both edges without consuming a
        // variable that supplied it.
        let v = self.expr(e)?;
        self.read(n, &v);
        let v = if v.owned { v } else { self.initialized(n, v) };
        let a = self.block(n);
        let b = self.block(n);
        self.end(Terminator::TestBoolean {
            source: v.place.clone(),
            yes: Edge::direct(a),
            no: Edge::direct(b),
        });
        self.current = Some(a);
        self.emit(n, FlowInstruction::Finalize(v.place.clone()));
        self.end(Terminator::Jump(Edge::direct(yes)));
        self.current = Some(b);
        self.emit(n, FlowInstruction::Finalize(v.place));
        self.end(Terminator::Jump(Edge::direct(no)));
        Ok(())
    }
    fn if_instruction(&mut self, i: &ast::IfInstruction) -> Result<(), ValidationError> {
        if let ast::Condition::Decompose(c) = &i.condition {
            return self.decomposition(c, &i.body, i.otherwise.as_ref(), false);
        }
        if let ast::Condition::Let(c) = &i.condition {
            return self.if_let(i, c);
        }
        let n = id(i);
        let yes = self.block(n);
        let no = self.block(n);
        let join = self.block(n);
        self.branch(&i.condition, yes, no)?;
        self.current = Some(yes);
        self.body(&i.body, false)?;
        self.end(Terminator::Jump(Edge::direct(join)));
        self.current = Some(no);
        if let Some(other) = &i.otherwise {
            match other {
                ast::ElseBranch::Block(b) => self.body(b, false)?,
                ast::ElseBranch::If(i) => self.if_instruction(i)?,
            }
        }
        self.end(Terminator::Jump(Edge::direct(join)));
        self.current = Some(join);
        Ok(())
    }
    fn place(&mut self, p: &ast::PlaceExpression) -> Result<(Place, Vec<SlotId>), ValidationError> {
        let s = self.symbol(id(&p.base))?;
        let mut place = self
            .env
            .get(&s)
            .cloned()
            .ok_or_else(|| gap("missing place binding"))?;
        let ty = self
            .context
            .and_then(|c| c.type_of_symbol(s))
            .or_else(|| self.program.type_of_symbol(s))
            .ok_or_else(|| gap("missing place base type"))?;
        let mut ty = self.substitute(ty)?;
        self.record_place(id(&p.base), &place);
        let mut temporaries = vec![];
        for projection in &p.projections {
            match projection {
                ast::PlaceProjection::Field(f) => {
                    let s = self
                        .context
                        .and_then(|c| c.values.place_member(id(f)))
                        .or_else(|| self.program.value_types().place_member(id(f)))
                        .ok_or_else(|| gap("missing field projection"))?;
                    let shape = self.shape(ty)?;
                    self.emit(
                        id(f),
                        FlowInstruction::Expand {
                            source: place.clone(),
                            shape,
                        },
                    );
                    place = place.component(Component::Field(s));
                    self.record_place(id(f), &place);
                    ty = self.ty(id(f))?;
                }
                ast::PlaceProjection::Index(i) => {
                    let saved = self
                        .context
                        .and_then(|c| c.values.index(id(i)))
                        .or_else(|| self.program.value_types().index(id(i)))
                        .ok_or_else(|| gap("missing saved indexed-place typing"))?;
                    if saved.method.is_none()
                        && matches!(
                            self.types.get(saved.receiver),
                            Some(Type::Sequence(_) | Type::Array(..))
                        )
                    {
                        let result = self.sequence_index(
                            id(i),
                            Value {
                                place,
                                ty,
                                owned: false,
                            },
                            &i.index,
                            saved.result,
                        )?;
                        place = result.place;
                        self.record_place(id(i), &place);
                        ty = result.ty;
                        continue;
                    }
                    let symbol = saved
                        .method
                        .ok_or_else(|| gap("indexed place has no saved implementation"))?;
                    let contract = self
                        .program
                        .signature(symbol)
                        .and_then(|s| s.receiver.as_ref())
                        .ok_or_else(|| gap("indexed place has no receiver contract"))?
                        .contract;
                    let receiver = self.acquire(
                        id(i),
                        Value {
                            place,
                            ty,
                            owned: false,
                        },
                        contract,
                    );
                    let index = self.expr(&i.index)?;
                    let result = self.method(id(i), symbol, receiver, vec![index])?;
                    place = result.place;
                    self.record_place(id(i), &place);
                    ty = result.ty;
                    temporaries.push(place.slot);
                }
            }
        }
        self.record_place(id(p), &place);
        Ok((place, temporaries))
    }
}
