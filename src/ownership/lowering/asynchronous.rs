use super::*;

impl Lowerer<'_> {
    pub(super) fn await_value(
        &mut self,
        value: &ast::AwaitExpression,
    ) -> Result<Value, ValidationError> {
        let node = id(value);
        let info = self
            .context
            .and_then(|c| c.values.awaiting(node))
            .or_else(|| self.program.value_types().awaiting(node))
            .ok_or_else(|| gap("missing saved await typing"))?
            .clone();
        self.consume_future(node, &value.operand, info.future, true)
    }

    pub(super) fn consume_future(
        &mut self,
        node: NodeId,
        expression: &ast::Expression,
        ty: TypeId,
        suspend: bool,
    ) -> Result<Value, ValidationError> {
        let future_ty = self.substitute(ty)?;
        let Some(Type::Future(future)) = self.types.get(future_ty).cloned() else {
            return Err(gap("await operand has no generated future state"));
        };
        let operand = self.expr(expression)?;
        let operand = self.acquire(
            node,
            operand,
            ParameterContract {
                retain: true,
                read: false,
                send: false,
            },
        );
        // A pending child keeps the parent's scopes and stored input state live.
        if suspend {
            self.emit(node, FlowInstruction::Suspend);
        }
        let outputs: Vec<_> = future.parameters.iter().map(|_| self.slot()).collect();
        self.emit(
            node,
            FlowInstruction::OpenCapture {
                source: operand.place,
                outputs: outputs.clone(),
                origin: LabelOrigin::Temporary(node),
            },
        );
        let key =
            super::super::effects::callable_key(self.program, future.declaration, future.arguments);
        let output = self.slot();
        self.emit(
            node,
            FlowInstruction::Invoke {
                callee: key,
                arguments: outputs.iter().map(|&s| Place::whole(s)).collect(),
                descriptor: None,
                output,
                cleanup: outputs,
            },
        );
        if future
            .return_contract
            .as_ref()
            .is_some_and(|c| c.caller_scoped)
        {
            self.emit(node, FlowInstruction::Limit(Place::whole(output)));
        }
        Ok(Value {
            place: Place::whole(output),
            ty: self.substitute(future.return_type)?,
            owned: true,
        })
    }
}

/// Compiler-generated anonymous bodies have no source header. A capture
/// returned by identity keeps its original physical slot. Derive sources
/// from the same lowered bindings used by the normal body checker, then
/// check every exit against this interface as for a named async function.
pub(super) fn block_outputs(
    graph: &FlowGraph,
    inputs: &[EffectParameter],
) -> types::ReturnContract {
    let mut origins: HashMap<_, _> = inputs
        .iter()
        .enumerate()
        .map(|(i, p)| (p.slot, vec![types::ReturnSource::input(i)]))
        .collect();
    let mut contract = types::ReturnContract::default();
    for block in &graph.blocks {
        for step in &block.instructions {
            let FlowInstruction::Bind { slot, value, .. } = &step.instruction else {
                continue;
            };
            let mut add = |source: &Place| {
                if source.path.is_empty() {
                    if let Some(from) = origins.get(&source.slot).cloned() {
                        origins.entry(*slot).or_default().extend(from);
                    }
                }
            };
            match value {
                ValueInit::Acquire { source, .. } | ValueInit::Move(source) => add(source),
                ValueInit::Aggregate { components, .. } => components.values().for_each(add),
                _ => {}
            }
        }
        if let Terminator::Exit {
            value: Some(slot), ..
        } = block.terminator
            && let Some(sources) = origins.get(&slot)
            && !contract.alternatives.contains(sources)
        {
            contract.alternatives.push(sources.clone());
        }
    }
    contract
}
