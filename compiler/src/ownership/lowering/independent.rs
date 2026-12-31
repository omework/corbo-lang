//! Independent construction forwards T's validated constructor interface.
//! Resolution packages the acquisition itself on the hit edge. Even for a
//! scalar this is a temporary possession until an assignment copies it.
use super::*;
use types::storage::{Access, Allocation};

impl Lowerer<'_> {
    pub(super) fn independent(
        &mut self,
        c: &ast::CallExpression,
        a: &Allocation,
    ) -> Result<Value, ValidationError> {
        let n = id(c);
        let ty = self.ty(n)?;
        let element = self.substitute(a.element)?;
        if a.op == Access::Construct {
            let mut args = vec![];
            let mut cleanup = vec![];
            if let Some(ctor) = &a.constructor {
                self.lower_call_arguments(
                    c,
                    ctor,
                    &ctor.contracts,
                    element,
                    &mut args,
                    &mut cleanup,
                )?;
            } else {
                let arg = &c.arguments[0];
                let v = self.expr(&arg.value)?;
                if v.owned {
                    cleanup.push(v.place.slot)
                }
                let v = self.call_argument(
                    id(arg),
                    v,
                    element,
                    ParameterContract { read: true, ..TEMP },
                )?;
                cleanup.push(v.place.slot);
                args.push(v.place);
            }
            let result = self.fresh(n, ty)?;
            self.emit(
                n,
                FlowInstruction::StaticDestination {
                    element,
                    scalar: if a.constructor.is_none() {
                        Some(args[0].clone())
                    } else {
                        None
                    },
                },
            );
            let item = if let Some(ctor) = &a.constructor {
                let v =
                    self.invoke_typed(n, ctor, args, std::mem::take(&mut cleanup), None, element)?;
                cleanup.push(v.place.slot);
                Some(v.place)
            } else {
                None
            };
            self.emit(
                n,
                FlowInstruction::PublishStatic {
                    descriptor: result.place.component(Component::Field(a.field)),
                    field: a.field,
                    item,
                    element,
                },
            );
            self.emit(
                n,
                FlowInstruction::Finish {
                    slots: cleanup,
                    survivors: vec![result.place.clone()],
                },
            );
            return Ok(result);
        }
        let source = self.expr(&c.arguments[0].value)?;
        let descriptor = source.place.component(Component::Field(a.field));
        if a.op == Access::IntoStatic {
            // Reserve only the returned descriptor. Ordinary drops processing
            // consumes the receiver after this operation finishes.
            let result = self.fresh(n, ty)?;
            self.emit(
                n,
                FlowInstruction::TransferStaticKey {
                    descriptor,
                    destination: result.place.clone(),
                },
            );
            return Ok(result);
        }
        if a.op == Access::Free {
            self.emit(n, FlowInstruction::FreeStatic { descriptor });
            if source.owned {
                self.emit(n, FlowInstruction::Finalize(source.place))
            }
            return self.fresh(n, ty);
        }
        // Resolve once. Only the hit edge can materialize the bounded
        // location and open it with the normal valueof operation. Never
        // pass a scalar through an implicit payload copy on this path.
        let (some, none) = a.variants;
        let address = self
            .types
            .intern(Type::Address(element))
            .map_err(|_| gap("missing independent address type"))?;
        let boolean = self
            .types
            .intern(Type::Builtin(ast::BuiltinTypeKind::Bool))
            .unwrap();
        let shape = self.shape(boolean)?;
        let test = self.slot();
        self.emit(
            n,
            FlowInstruction::ResolveStatic {
                descriptor: descriptor.clone(),
                output: test,
                shape,
                origin: LabelOrigin::Temporary(n),
                element,
            },
        );
        let yes = self.block(n);
        let no = self.block(n);
        let join = self.block(n);
        self.end(Terminator::TestBoolean {
            source: Place::whole(test),
            yes: Edge::direct(yes),
            no: Edge::direct(no),
        });
        let slot = self.slot();
        let shape = self.shape(ty)?;
        for (block, tag) in [(yes, some), (no, none)] {
            self.current = Some(block);
            self.emit(n, FlowInstruction::Finalize(Place::whole(test)));
            let value = if tag == some {
                let binding =
                    self.form_address(n, address, descriptor.component(Component::Target))?;
                let payload = self.open_address(n, binding.place.clone(), element)?;
                self.emit(n, FlowInstruction::Finalize(binding.place));
                ValueInit::Aggregate {
                    ty,
                    components: BTreeMap::from([(Component::Alternative(some, 0), payload.place)]),
                }
            } else {
                ValueInit::Fresh(shape.clone())
            };
            self.emit(
                n,
                FlowInstruction::Bind {
                    slot,
                    origin: LabelOrigin::Temporary(n),
                    value,
                },
            );
            if tag == some {
                self.emit(
                    n,
                    FlowInstruction::Expand {
                        source: Place::whole(slot),
                        shape: shape.clone(),
                    },
                )
            }
            self.emit(
                n,
                FlowInstruction::RestrictAlternatives {
                    source: Place::whole(slot),
                    allowed: std::collections::BTreeSet::from([tag]),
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
}
