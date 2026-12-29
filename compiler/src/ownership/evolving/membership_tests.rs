use super::*;

fn attach(f: &mut Fixture, root: LabelId, receipt: LabelId) {
    f.state.bind_slot(SlotId(0), Some(root)).unwrap();
    f.state.bind_slot(SlotId(1), Some(receipt)).unwrap();
    Engine::new(&mut f.ids, &f.symbols, &f.types)
        .hold_resource_evolving(
            &mut f.state,
            &Place::whole(SlotId(0)),
            &Place::whole(SlotId(1)),
        )
        .unwrap();
}

#[test]
fn membership_moves_with_its_binding_and_restitutes_the_original_resource() {
    let mut f = Fixture::new();
    let [a, receipt, root, moved] = [f.label(0), f.label(1), f.label(2), f.label(3)];
    let original = f.birth(a, &ValueShape::leaf(f.scalar));
    f.birth(root, &ValueShape::leaf(f.tuple));
    f.acquire(Region::whole(a), receipt, ACQUIRE);
    attach(&mut f, root, receipt);
    assert_eq!(f.available(&original), f.state.guards.falsehood());
    f.operation(&Operation::Move {
        source: Region::whole(root),
        destination: moved,
    });
    assert_eq!(f.available(&original), f.state.guards.falsehood());
    let ended = f.operation(&Operation::Finalize {
        source: Region::whole(moved),
    });
    assert!(ended.actions.iter().any(|a| a.kind == ActionKind::Restore));
    assert_eq!(f.available(&original), f.state.guards.truth());
    assert!(matches!(
        f.state.binding(moved).unwrap().as_known(),
        Some(EncounteredBinding::Ended)
    ));
}

#[test]
fn an_internal_receipt_covers_only_the_complete_aggregate() {
    let mut f = Fixture::new();
    let [root, receipt, moved] = [f.label(0), f.label(1), f.label(2)];
    let original = Component::Index(0);
    let carrier = Component::Index(1);
    let shape = ValueShape {
        ty: f.tuple,
        children: BTreeMap::from([
            (original, ValueShape::leaf(f.scalar)),
            (carrier, ValueShape::leaf(f.scalar)),
        ]),
        opaque: false,
    };
    let aggregate = f.birth(root, &shape);
    let mut masked = aggregate.clone();
    masked.path.push(original);
    f.acquire(Region::whole(root).component(original), receipt, ACQUIRE);
    assert_eq!(f.available(&aggregate), f.state.guards.falsehood());
    f.state.bind_slot(SlotId(0), Some(root)).unwrap();
    f.state.bind_slot(SlotId(1), Some(receipt)).unwrap();
    Engine::new(&mut f.ids, &f.symbols, &f.types)
        .hold_resource_evolving(
            &mut f.state,
            &Place::whole(SlotId(0)).component(carrier),
            &Place::whole(SlotId(1)),
        )
        .unwrap();
    assert_eq!(f.available(&aggregate), f.state.guards.truth());
    assert_eq!(f.available(&masked), f.state.guards.falsehood());
    let next = position(&f.operation(&Operation::Move {
        source: Region::whole(root),
        destination: moved,
    }));
    let mut shadow = next.clone();
    shadow.path.push(original);
    assert_eq!(f.available(&next), f.state.guards.truth());
    assert_eq!(f.available(&shadow), f.state.guards.falsehood());
    let end = f.operation(&Operation::Finalize {
        source: Region::whole(moved),
    });
    assert_eq!(
        end.actions
            .iter()
            .filter(|a| a.kind == ActionKind::Restore)
            .count(),
        1
    );
}

#[test]
fn conditional_memberships_share_the_exact_source_decision_without_worlds() {
    let mut f = Fixture::new();
    let [a, b, x, y, root] = [f.label(0), f.label(1), f.label(2), f.label(3), f.label(4)];
    let first = f.birth(a, &ValueShape::leaf(f.scalar));
    let second = f.birth(b, &ValueShape::leaf(f.scalar));
    f.birth(root, &ValueShape::leaf(f.tuple));
    let selected = f.state.guards.new_predicate();
    let other = f.state.guards.not(selected).unwrap();
    f.state.set_reachable(selected).unwrap();
    f.acquire(Region::whole(a), x, ACQUIRE);
    attach(&mut f, root, x);
    f.state.set_reachable(other).unwrap();
    f.acquire(Region::whole(b), y, ACQUIRE);
    attach(&mut f, root, y);
    let all = f.state.guards.truth();
    f.state.set_reachable(all).unwrap();
    assert_eq!(f.available(&first), other);
    assert_eq!(f.available(&second), selected);
    f.operation(&Operation::Finalize {
        source: Region::whole(root),
    });
    assert_eq!(f.available(&first), all);
    assert_eq!(f.available(&second), all);
}

#[test]
fn a_failed_membership_edit_rolls_back_the_binding_and_stack() {
    let mut f = Fixture::new();
    let root = f.label(0);
    let position = f.birth(root, &ValueShape::leaf(f.tuple));
    f.state.bind_slot(SlotId(0), Some(root)).unwrap();
    let old = f.state.binding(root).unwrap().clone();
    assert!(
        Engine::new(&mut f.ids, &f.symbols, &f.types)
            .hold_resource_evolving(
                &mut f.state,
                &Place::whole(SlotId(0)),
                &Place::whole(SlotId(0)),
            )
            .is_err()
    );
    assert_eq!(f.state.binding(root), Some(&old));
    assert_eq!(f.available(&position), f.state.guards.truth());
}

#[test]
fn a_live_loan_from_a_member_pins_the_carrier_until_restitution() {
    let mut f = Fixture::new();
    let [source, receipt, carrier, loan] = [f.label(0), f.label(1), f.label(2), f.label(3)];
    let original = f.birth(source, &ValueShape::leaf(f.scalar));
    let root = f.birth(carrier, &ValueShape::leaf(f.tuple));
    f.acquire(Region::whole(source), receipt, ACQUIRE);
    attach(&mut f, carrier, receipt);
    let member = f
        .state
        .resource_memberships(&root)
        .into_iter()
        .find_map(|value| value.as_known().cloned().flatten())
        .unwrap();
    Engine::new(&mut f.ids, &f.symbols, &f.types)
        .transfer_position_evolving(&mut f.state, &member, loan, ACQUIRE)
        .unwrap();
    assert_eq!(f.available(&root), f.state.guards.falsehood());
    let before = f.state.binding(carrier).cloned();
    let mut engine = Engine::new(&mut f.ids, &f.symbols, &f.types);
    assert!(
        engine
            .begin_operation_evolving(
                &mut f.state,
                &Operation::Move {
                    source: Region::whole(carrier),
                    destination: receipt,
                }
            )
            .is_err()
    );
    assert_eq!(f.state.binding(carrier), before.as_ref());
    f.operation(&Operation::Finalize {
        source: Region::whole(loan),
    });
    assert_eq!(f.available(&root), f.state.guards.truth());
    assert_eq!(f.available(&original), f.state.guards.falsehood());
    f.operation(&Operation::Finalize {
        source: Region::whole(carrier),
    });
    assert_eq!(f.available(&original), f.state.guards.truth());
}

#[test]
fn scoped_address_recovers_the_same_storage_and_restitutes_in_stack_order() {
    let mut f = Fixture::new();
    let scalar = f.scalar;
    let address = f.types.intern(crate::types::Type::Address(scalar)).unwrap();
    assert!(f.types.is_scoped(address));
    let [source, receipt, binding] = [f.label(0), f.label(1), f.label(2)];
    let original = f.birth(source, &ValueShape::leaf(scalar));
    let carrier = f.birth(binding, &ValueShape::leaf(address));
    f.acquire(Region::whole(source), receipt, ACQUIRE);
    f.state.bind_slot(SlotId(0), Some(binding)).unwrap();
    f.state.bind_slot(SlotId(1), Some(receipt)).unwrap();
    let mut engine = Engine::new(&mut f.ids, &f.symbols, &f.types);
    assert!(!engine.is_scalar(address));
    let place = Place::whole(SlotId(0));
    for action in [
        FlowInstruction::BindAddress {
            binding: place.clone(),
            receipt: Place::whole(SlotId(1)),
        },
        FlowInstruction::Limit(place.clone()),
    ] {
        engine
            .immediate_instruction_evolving(&mut f.state, &action)
            .unwrap()
            .unwrap();
    }
    let recovered = engine
        .immediate_instruction_evolving(
            &mut f.state,
            &FlowInstruction::ValueOf {
                binding: place,
                output: SlotId(2),
                origin: LabelOrigin::Temporary(NodeId::new(4)),
                shape: ValueShape::leaf(scalar),
            },
        )
        .unwrap()
        .unwrap();
    let selected = recovered.value.as_known().unwrap().as_ref().unwrap();
    assert_eq!(selected.address, original.address);
    let loan = f.state.slot(SlotId(2)).unwrap().as_known().unwrap();
    let SlotValue::Owned(loan) = *loan else {
        panic!("expected a live acquisition")
    };
    assert_eq!(f.available(&carrier), f.state.guards.falsehood());
    f.operation(&Operation::Finalize {
        source: Region::whole(loan),
    });
    assert_eq!(f.available(&carrier), f.state.guards.truth());
    assert_eq!(f.available(&original), f.state.guards.falsehood());
    f.operation(&Operation::Finalize {
        source: Region::whole(binding),
    });
    assert_eq!(f.available(&original), f.state.guards.truth());
}

#[test]
fn location_copy_is_not_a_second_owner_and_only_exact_restitution_releases_access() {
    let mut f = Fixture::new();
    let scalar = f.scalar;
    let location = f.types.intern(Type::UnsafeAddress(scalar)).unwrap();
    let [source, receipt, binding, nested] = [f.label(0), f.label(1), f.label(2), f.label(3)];
    let original = f.birth(source, &ValueShape::leaf(scalar));
    let state = f.birth(binding, &ValueShape::leaf(location));
    f.acquire(Region::whole(source), receipt, ACQUIRE);
    attach(&mut f, binding, receipt);
    let all = f.state.guards.truth();
    let never = f.state.guards.falsehood();
    let mut engine = Engine::new(&mut f.ids, &f.symbols, &f.types);
    let copied = engine
        .immediate_instruction_evolving(
            &mut f.state,
            &FlowInstruction::AddressOf {
                source: Place::whole(SlotId(0)),
                output: SlotId(2),
                origin: LabelOrigin::Temporary(NodeId::new(4)),
                shape: ValueShape::leaf(location),
            },
        )
        .unwrap()
        .unwrap();
    let descriptor = copied.value.as_known().unwrap().clone().unwrap();
    assert!(f.state.resource_memberships(&descriptor).is_empty());
    let acquired = engine
        .immediate_instruction_evolving(
            &mut f.state,
            &FlowInstruction::ValueOf {
                binding: Place::whole(SlotId(2)),
                output: SlotId(3),
                origin: LabelOrigin::Temporary(NodeId::new(5)),
                shape: ValueShape::leaf(scalar),
            },
        )
        .unwrap()
        .unwrap();
    assert_eq!(
        acquired.value.as_known().unwrap().as_ref().unwrap().address,
        original.address
    );
    engine
        .protect_projected_result(
            &mut f.state,
            &[(all, descriptor.clone())],
            &acquired.value,
            all,
        )
        .unwrap();
    let SlotValue::Owned(loan) = *f.state.slot(SlotId(3)).unwrap().as_known().unwrap() else {
        panic!("missing projected value")
    };
    f.acquire(Region::whole(loan), nested, ACQUIRE);
    f.restore(Region::whole(nested));
    assert_eq!(f.available(&descriptor), never);
    f.restore(Region::whole(loan));
    assert_eq!(f.available(&descriptor), all);
    assert_eq!(f.available(&state), all);
    let SlotValue::Owned(peer) = *f.state.slot(SlotId(2)).unwrap().as_known().unwrap() else {
        panic!("missing descriptor")
    };
    f.operation(&Operation::Finalize {
        source: Region::whole(peer),
    });
    assert_eq!(f.available(&original), never);
    f.operation(&Operation::Finalize {
        source: Region::whole(binding),
    });
    assert_eq!(f.available(&original), all);
}
