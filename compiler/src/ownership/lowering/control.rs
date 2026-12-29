use super::*;

impl Lowerer<'_> {
    fn value_table(&self) -> &types::ValueTable {
        self.context
            .map(|c| &c.values)
            .unwrap_or_else(|| self.program.value_types())
    }
    pub(super) fn take_payload(
        &mut self,
        n: NodeId,
        source: &Value,
        tag: SymbolId,
        ty: TypeId,
        scoped_binding: bool,
    ) -> Result<Value, ValidationError> {
        let shape = self.shape(source.ty)?;
        let mut components = vec![];
        let mut values = vec![];
        for (&component, child) in &shape.children {
            if matches!(component,Component::Alternative(t,_) if t==tag) {
                let slot = self.slot();
                components.push((component, slot, LabelOrigin::Temporary(n)));
                values.push((component, slot, child.ty));
            }
        }
        if values.is_empty() {
            return self.fresh(n, ty);
        }
        self.emit(
            n,
            FlowInstruction::Unpack {
                source: source.place.clone(),
                components,
                scoped_binding,
            },
        );
        if values.len() == 1 {
            let (_, slot, t) = values[0];
            return Ok(Value {
                place: Place::whole(slot),
                ty: t,
                owned: true,
            });
        }
        let components = values
            .into_iter()
            .enumerate()
            .map(|(i, (_, slot, _))| (Component::Index(i as u64), Place::whole(slot)))
            .collect();
        Ok(self.bind(
            n,
            LabelOrigin::Temporary(n),
            ValueInit::Aggregate { ty, components },
            ty,
        ))
    }
    pub(super) fn bind_name(
        &mut self,
        name: &ast::Identifier,
        value: Value,
    ) -> Result<(), ValidationError> {
        let n = id(name);
        let symbol = self.declared(n)?;
        let value = self.initialized(n, value);
        let slot = self.slot();
        self.emit(
            n,
            FlowInstruction::Bind {
                slot,
                origin: LabelOrigin::Binding(symbol),
                value: ValueInit::Move(value.place),
            },
        );
        self.declare_place(symbol, Place::whole(slot));
        Ok(())
    }
    /// Called only on the success edge, inside its binding scope.
    pub(super) fn bind_condition(
        &mut self,
        condition: &ast::LetCondition,
        value: &Value,
        success: SymbolId,
    ) -> Result<(), ValidationError> {
        let n = id(condition);
        let init = self
            .value_table()
            .initialization(n)
            .cloned()
            .ok_or_else(|| gap("missing saved condition initialization"))?;
        let ty = self.substitute(init.ty)?;
        let field = Component::Alternative(success, 0);
        let payload = if init.operator == ast::AssignmentOperatorKind::Temporary
            && self
                .shape(value.ty)?
                .children
                .get(&field)
                .is_some_and(|child| child.ty == ty)
        {
            // Acquire the selected place directly. The wrapper stays alive
            // until the successful scope has restituted its payload.
            Value {
                place: value.place.component(field),
                ty,
                owned: false,
            }
        } else {
            // Unit and synthesized tuples have no single payload position.
            // Their normal initialization must also pass the origin check.
            self.take_payload(n, value, success, ty, true)?
        };
        self.initialize_binding(
            &condition.binding,
            payload,
            init.operator,
            init.value,
            condition.scope_mutation().as_ref(),
        )?;
        Ok(())
    }

    pub(super) fn if_let(
        &mut self,
        i: &ast::IfInstruction,
        c: &ast::LetCondition,
    ) -> Result<(), ValidationError> {
        let n = id(c);
        let typing = self
            .value_table()
            .question(n)
            .cloned()
            .ok_or_else(|| gap("missing saved let-condition typing"))?;
        let value = self.expr(&c.call)?;
        let yes = self.block(n);
        let no = self.block(n);
        let join = self.block(n);
        self.end(Terminator::TestAlternative {
            source: value.place.clone(),
            alternative: typing.success,
            yes: Edge::direct(yes),
            no: Edge::direct(no),
        });
        let prior = self.env.clone();
        self.current = Some(yes);
        let scope = self.opened(n)?;
        self.emit(n, FlowInstruction::EnterScope(scope));
        self.depth += 1;
        self.bind_condition(c, &value, typing.success)?;
        self.body(&i.body, false)?;
        if self.current.is_some() {
            self.emit(n, FlowInstruction::LeaveScope { carry: None });
        }
        self.depth -= 1;
        self.env = prior;
        self.emit(
            n,
            FlowInstruction::Finish {
                slots: vec![value.place.slot],
                survivors: vec![],
            },
        );
        self.end(Terminator::Jump(Edge::direct(join)));
        self.current = Some(no);
        self.emit(n, FlowInstruction::Finalize(value.place));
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
    pub(super) fn question(
        &mut self,
        q: &ast::QuestionExpression,
    ) -> Result<Value, ValidationError> {
        let n = id(q);
        let info = self
            .value_table()
            .question(n)
            .cloned()
            .ok_or_else(|| gap("missing saved question typing"))?;
        let value = self.expr(&q.operand)?;
        let value = if value.owned {
            value
        } else {
            self.acquire(n, value, TEMP)
        };
        let success = self.block(n);
        let failure = self.block(n);
        self.end(Terminator::TestAlternative {
            source: value.place.clone(),
            alternative: info.success,
            yes: Edge::direct(success),
            no: Edge::direct(failure),
        });
        self.current = Some(failure);
        match &q.suffix.action {
            ast::QuestionAction::Propagate => {
                let target = self.substitute(
                    info.propagation
                        .ok_or_else(|| gap("missing saved propagation target"))?,
                )?;
                let returned = if target == value.ty {
                    value.clone()
                } else {
                    self.rewrap_variant(n, &value, info.failure, target)?
                };
                self.return_value(n, Some(returned))?;
            }
            ast::QuestionAction::Return { value: returned } => {
                let returned = returned.as_ref().map(|e| self.expr(e)).transpose()?;
                self.return_value(n, returned)?;
            }
            ast::QuestionAction::Break | ast::QuestionAction::Continue => {
                let target = *self
                    .loops
                    .last()
                    .ok_or_else(|| gap("question control exit outside loop"))?;
                self.emit(n, FlowInstruction::Finalize(value.place.clone()));
                self.end(Terminator::Jump(Edge {
                    target: if matches!(q.suffix.action, ast::QuestionAction::Break) {
                        target.end
                    } else {
                        target.next
                    },
                    unwind: self.depth - target.depth,
                    carry: None,
                }));
            }
        }
        self.current = Some(success);
        let ty = self.substitute(info.value)?;
        let result = self.take_payload(n, &value, info.success, ty, false)?;
        self.emit(
            n,
            FlowInstruction::Finish {
                slots: vec![value.place.slot],
                survivors: vec![result.place.clone()],
            },
        );
        Ok(result)
    }
    /// Rebuild only the wrapper type; its active payload keeps its original
    /// bounded storage and restitution links through Unpack/Aggregate/Finish.
    fn rewrap_variant(
        &mut self,
        n: NodeId,
        source: &Value,
        tag: SymbolId,
        target: TypeId,
    ) -> Result<Value, ValidationError> {
        let source_shape = self.shape(source.ty)?;
        let mut unpack = vec![];
        let mut components = BTreeMap::new();
        for &component in source_shape.children.keys() {
            if matches!(component, Component::Alternative(t, _) if t == tag) {
                let slot = self.slot();
                unpack.push((component, slot, LabelOrigin::Temporary(n)));
                components.insert(component, Place::whole(slot));
            }
        }
        if !unpack.is_empty() {
            self.emit(
                n,
                FlowInstruction::Unpack {
                    source: source.place.clone(),
                    components: unpack,
                    scoped_binding: false,
                },
            );
        }
        let result = self.wrap_variant(n, tag, target, components)?;
        self.emit(
            n,
            FlowInstruction::Finish {
                slots: vec![source.place.slot],
                survivors: vec![result.place.clone()],
            },
        );
        Ok(result)
    }
    fn wrap_variant(
        &mut self,
        n: NodeId,
        tag: SymbolId,
        target: TypeId,
        components: BTreeMap<Component, Place>,
    ) -> Result<Value, ValidationError> {
        let result = self.bind(
            n,
            LabelOrigin::Temporary(n),
            ValueInit::Aggregate {
                ty: target,
                components,
            },
            target,
        );
        let shape = self.shape(target)?;
        self.emit(
            n,
            FlowInstruction::Expand {
                source: result.place.clone(),
                shape,
            },
        );
        self.emit(
            n,
            FlowInstruction::RestrictAlternatives {
                source: result.place.clone(),
                allowed: std::collections::BTreeSet::from([tag]),
            },
        );
        Ok(result)
    }
    fn test_pattern(
        &mut self,
        p: &ast::Pattern,
        source: &Value,
        yes: BlockId,
        no: BlockId,
    ) -> Result<(), ValidationError> {
        let n = id(p);
        match p {
            ast::Pattern::Binding(_) | ast::Pattern::Wildcard(_) => {
                self.end(Terminator::Jump(Edge::direct(yes)))
            }
            ast::Pattern::Variant(v) => {
                let tag = self
                    .value_table()
                    .variant(n)
                    .ok_or_else(|| gap("missing saved pattern variant"))?;
                let mut next = if v.arguments.is_empty() {
                    yes
                } else {
                    self.block(n)
                };
                self.end(Terminator::TestAlternative {
                    source: source.place.clone(),
                    alternative: tag,
                    yes: Edge::direct(next),
                    no: Edge::direct(no),
                });
                for (i, p) in v.arguments.iter().enumerate() {
                    self.current = Some(next);
                    next = if i + 1 == v.arguments.len() {
                        yes
                    } else {
                        self.block(n)
                    };
                    let ty = self.ty(id(p))?;
                    let child = Value {
                        place: source
                            .place
                            .component(Component::Alternative(tag, i as u64)),
                        ty,
                        owned: false,
                    };
                    self.test_pattern(p, &child, next, no)?;
                }
            }
            ast::Pattern::Literal(p) => {
                self.read(n, source);
                if let ast::Literal::Boolean(b) = &p.literal {
                    let (yes, no) = if b.value { (yes, no) } else { (no, yes) };
                    self.end(Terminator::TestBoolean {
                        source: source.place.clone(),
                        yes: Edge::direct(yes),
                        no: Edge::direct(no),
                    });
                } else {
                    self.end(Terminator::TestEqual {
                        source: source.place.clone(),
                        operand: id(&p.literal),
                        negative: false,
                        yes: Edge::direct(yes),
                        no: Edge::direct(no),
                    });
                }
            }
            ast::Pattern::Negative(p) => {
                self.read(n, source);
                self.end(Terminator::TestEqual {
                    source: source.place.clone(),
                    operand: id(&p.literal),
                    negative: true,
                    yes: Edge::direct(yes),
                    no: Edge::direct(no),
                });
            }
        }
        Ok(())
    }
    /// Match arms keep their existing initializer. A decomposition instead
    /// opens a temporary owner for each named position, including scalars.
    fn bind_pattern(
        &mut self,
        p: &ast::Pattern,
        source: &Value,
        mut temporary: Option<&mut Vec<(SymbolId, Value)>>,
    ) -> Result<(), ValidationError> {
        match p {
            ast::Pattern::Binding(b) => {
                if let Some(selected) = temporary {
                    let symbol = self.declared(id(b))?;
                    let owner = self.bind(
                        id(b),
                        LabelOrigin::Binding(symbol),
                        ValueInit::Acquire {
                            source: source.place.clone(),
                            contract: TEMP,
                        },
                        source.ty,
                    );
                    self.declare_place(symbol, owner.place.clone());
                    selected.push((symbol, owner));
                } else {
                    self.bind_name(&b.name, source.clone())?;
                }
            }
            ast::Pattern::Variant(v) => {
                let tag = self
                    .value_table()
                    .variant(id(p))
                    .ok_or_else(|| gap("missing saved pattern variant"))?;
                for (i, p) in v.arguments.iter().enumerate() {
                    let ty = self.ty(id(p))?;
                    let child = Value {
                        place: source
                            .place
                            .component(Component::Alternative(tag, i as u64)),
                        ty,
                        owned: false,
                    };
                    self.bind_pattern(p, &child, temporary.as_deref_mut())?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    /// Reuse the same discriminant test for a branch and a first-class bool.
    /// A temporary scrutinee ends on either edge before the next instruction.
    pub(super) fn variant_branch(
        &mut self,
        test: &ast::VariantTestExpression,
        yes: BlockId,
        no: BlockId,
    ) -> Result<(), ValidationError> {
        let n = id(test);
        let source = self.expr(&test.value)?;
        let (yes, no) = if test.negated { (no, yes) } else { (yes, no) };
        if !source.owned {
            return self.test_pattern(&test.pattern, &source, yes, no);
        }
        let hit = self.block(n);
        let miss = self.block(n);
        self.test_pattern(&test.pattern, &source, hit, miss)?;
        for (edge, target) in [(hit, yes), (miss, no)] {
            self.current = Some(edge);
            self.emit(n, FlowInstruction::Finalize(source.place.clone()));
            self.end(Terminator::Jump(Edge::direct(target)));
        }
        Ok(())
    }

    pub(super) fn variant_boolean(
        &mut self,
        test: &ast::VariantTestExpression,
        ty: TypeId,
    ) -> Result<Value, ValidationError> {
        let n = id(test);
        let yes = self.block(n);
        let no = self.block(n);
        let join = self.block(n);
        self.variant_branch(test, yes, no)?;
        let slot = self.slot();
        let shape = self.shape(ty)?;
        for (block, bit) in [(yes, true), (no, false)] {
            self.current = Some(block);
            self.emit(
                n,
                FlowInstruction::Bind {
                    slot,
                    origin: LabelOrigin::Temporary(n),
                    value: ValueInit::Boolean(shape.clone(), bit),
                },
            );
            self.end(Terminator::Jump(Edge::direct(join)));
        }
        self.current = Some(join);
        Ok(Value {
            place: Place::whole(slot),
            ty,
            owned: true,
        })
    }

    /// The condition scope owns the scrutinee temporary and all bindings.
    /// Every candidate tag is checked before the first acquisition. Ordinary
    /// edge unwinding restores the payloads on failure, continue and break.
    pub(super) fn decomposition(
        &mut self,
        c: &ast::DecompositionCondition,
        body: &ast::Block,
        otherwise: Option<&ast::ElseBranch>,
        repeat: bool,
    ) -> Result<(), ValidationError> {
        let n = id(c);
        let prior = self.env.clone();
        let join = self.block(n);
        let next = if repeat {
            let header = self.block(n);
            self.end(Terminator::Jump(Edge::direct(header)));
            self.current = Some(header);
            self.loops.push(LoopTarget {
                next: header,
                end: join,
                depth: self.depth,
            });
            header
        } else {
            join
        };
        let scope = self.opened(n)?;
        self.emit(n, FlowInstruction::EnterScope(scope));
        self.depth += 1;
        let value = self.expr(&c.value)?;
        let matched = self.block(n);
        let rejected = self.block(n);
        self.test_pattern(&c.pattern, &value, matched, rejected)?;
        self.current = Some(matched);
        let mut selected = Vec::new();
        self.bind_pattern(&c.pattern, &value, Some(&mut selected))?;
        if let Some(guard) = &c.guard {
            let mut reads = vec![];
            for (symbol, owner) in &selected {
                let read = self.acquire(n, owner.clone(), ParameterContract { read: true, ..TEMP });
                self.env.insert(*symbol, read.place.clone());
                reads.push(read.place);
            }
            let accepted = self.block(n);
            self.branch_expression(guard, accepted, rejected)?;
            self.current = Some(accepted);
            for place in reads.into_iter().rev() {
                self.emit(n, FlowInstruction::Finalize(place));
            }
            for (symbol, owner) in selected {
                self.env.insert(symbol, owner.place);
            }
        }
        self.body(body, false)?;
        self.emit(n, FlowInstruction::LeaveScope { carry: None });
        self.end(Terminator::Jump(Edge::direct(next)));
        self.depth -= 1;
        self.env = prior;
        if repeat {
            self.loops.pop();
        }
        self.current = Some(rejected);
        self.emit(n, FlowInstruction::LeaveScope { carry: None });
        if let Some(other) = otherwise {
            match other {
                ast::ElseBranch::Block(b) => self.body(b, false)?,
                ast::ElseBranch::If(i) => self.if_instruction(i)?,
            }
        }
        self.end(Terminator::Jump(Edge::direct(join)));
        self.current = Some(join);
        Ok(())
    }

    pub(super) fn match_instruction(
        &mut self,
        m: &ast::MatchInstruction,
    ) -> Result<(), ValidationError> {
        let n = id(m);
        let value = self.expr(&m.value)?;
        let value = if value.owned {
            value
        } else {
            self.acquire(n, value, TEMP)
        };
        let join = self.block(n);
        let prior = self.env.clone();
        for arm in &m.arms {
            let yes = self.block(id(arm));
            let no = self.block(id(arm));
            self.test_pattern(&arm.pattern, &value, yes, no)?;
            self.current = Some(yes);
            let scope = self.opened(id(arm))?;
            self.emit(n, FlowInstruction::EnterScope(scope));
            self.depth += 1;
            self.bind_pattern(&arm.pattern, &value, None)?;
            self.body(&arm.body, false)?;
            self.emit(n, FlowInstruction::LeaveScope { carry: None });
            self.depth -= 1;
            self.end(Terminator::Jump(Edge::direct(join)));
            self.env = prior.clone();
            self.current = Some(no);
        }
        self.end(Terminator::Jump(Edge::direct(join)));
        self.current = Some(join);
        self.emit(n, FlowInstruction::Finalize(value.place));
        Ok(())
    }
    pub(super) fn with_instruction(
        &mut self,
        w: &ast::WithInstruction,
    ) -> Result<(), ValidationError> {
        let n = id(w);
        let prior = self.env.clone();
        let scope = self.opened(id(&w.body))?;
        self.emit(n, FlowInstruction::EnterScope(scope));
        self.depth += 1;
        for binding in &w.bindings {
            let (target, contract, view) = match binding {
                ast::WithBinding::Whole(w) => (
                    &w.target,
                    ParameterContract {
                        send: false,
                        retain: w.contract.retain,
                        read: w.contract.read,
                    },
                    None,
                ),
                ast::WithBinding::Partial(w) => (
                    &w.target,
                    ParameterContract {
                        send: false,
                        retain: false,
                        read: w.contract.read,
                    },
                    Some(
                        self.value_table()
                            .with_view(id(w))
                            .ok_or_else(|| gap("missing saved partial-with type"))?,
                    ),
                ),
            };
            let symbol = self.symbol(id(target))?;
            let place = self
                .env
                .get(&symbol)
                .cloned()
                .ok_or_else(|| gap("with target has no ownership slot"))?;
            let ty = self
                .context
                .and_then(|c| c.type_of_symbol(symbol))
                .or_else(|| self.program.type_of_symbol(symbol))
                .ok_or_else(|| gap("with target type missing"))?;
            let ty = self.substitute(ty)?;
            let v = if let Some(view) = view {
                let view = self.substitute(view)?;
                let shape = self.shape(view)?;
                self.bind(
                    n,
                    LabelOrigin::Temporary(n),
                    ValueInit::View {
                        source: place,
                        shape,
                        read: contract.read,
                    },
                    view,
                )
            } else {
                self.acquire(
                    n,
                    Value {
                        place,
                        ty,
                        owned: false,
                    },
                    contract,
                )
            };
            self.declare_place(symbol, v.place);
        }
        for statement in &w.body.statements {
            if self.current.is_some() && self.program.is_active(id(statement)) != Some(false) {
                self.statement(statement)?;
            }
        }
        if let Some(tail) = &w.body.tail {
            let value = self.expr(tail)?;
            self.read(id(&**tail), &value);
            if value.owned {
                self.emit(n, FlowInstruction::Finalize(value.place));
            }
        }
        self.emit(n, FlowInstruction::LeaveScope { carry: None });
        self.depth -= 1;
        self.env = prior;
        Ok(())
    }
}
