//! Expand physical selections and intern only the reachable continuations.
use super::*;

/// A getter has already executed once. The replacement and the cleanup of
/// the old contents must use the very same selected destination. Split at
/// this instruction, before the first cleanup can change any of its inputs.
pub(super) fn lower_assignments(f: &mut Function) {
    fn select(mode: &mut Disposition, receipt: &Place, target: &Place) {
        match mode {
            Disposition::All(parts) => {
                for part in parts {
                    select(part, receipt, target)
                }
            }
            Disposition::Selected {
                receipt: r,
                candidate,
            } if r == receipt => *mode = Disposition::Definitive(candidate == target),
            _ => {}
        }
    }
    let mut index = 0;
    while index < f.blocks.len() {
        let block = &mut f.blocks[index];
        index += 1;
        let Some(at) = block
            .instructions
            .iter()
            .position(|i| matches!(i.instruction, Instruction::AssignSelected { .. }))
        else {
            continue;
        };
        let suffix = block.instructions.split_off(at + 1);
        let loc = block.instructions.pop().unwrap();
        let Instruction::AssignSelected {
            receipt,
            candidates,
            source,
            alias,
            definitive,
            site,
            materialize,
            kind,
        } = loc.instruction
        else {
            unreachable!()
        };
        let start = block
            .instructions
            .iter()
            .rposition(|i| {
                i.node != loc.node
                    || !matches!(
                        i.instruction,
                        Instruction::Finalize { .. } | Instruction::Cleanup { .. }
                    )
            })
            .map_or(0, |i| i + 1);
        let preceding = block.instructions.split_off(start);
        let terminator = std::mem::replace(&mut block.terminator, Terminator::Unreachable);
        let tail = BlockId(f.blocks.len());
        f.blocks.push(Block {
            instructions: suffix,
            terminator,
        });
        let mut branches = vec![];
        let direct = candidates.len() == 1;
        for candidate in candidates {
            let target = &candidate.place;
            let mut instructions = preceding.clone();
            for callback in &mut instructions {
                if let Instruction::Cleanup { disposition, .. }
                | Instruction::Finalize { disposition, .. } = &mut callback.instruction
                {
                    select(disposition, &receipt, target);
                }
            }
            let instruction = if alias {
                Instruction::Alias {
                    target: target.clone(),
                    source: source.clone(),
                    definitive,
                }
            } else {
                Instruction::Write {
                    target: target.clone(),
                    source: source.clone(),
                    site,
                    materialize,
                    kind,
                }
            };
            instructions.push(LocatedInstruction {
                instruction,
                node: loc.node,
                span: loc.span,
            });
            let destination = BlockId(f.blocks.len());
            f.blocks.push(Block {
                instructions,
                terminator: Terminator::Jump(tail),
            });
            let test = BindingTest {
                result: vec![AssignmentCandidate {
                    place: receipt.clone(),
                    guards: vec![],
                }],
                sources: vec![candidate],
            };
            branches.push((vec![test], destination));
        }
        f.blocks[index - 1].terminator = if direct {
            Terminator::Jump(branches[0].1)
        } else {
            // No overlapping live acquisitions are legal here. A missing
            // physical target is a broken boundary, never a default write.
            let fallback = BlockId(f.blocks.len());
            f.blocks.push(Block {
                instructions: vec![],
                terminator: Terminator::Unreachable,
            });
            Terminator::SelectBinding { branches, fallback }
        };
    }
}

#[derive(Default)]
pub(super) struct Blocks {
    reads: Vec<BTreeMap<SlotId, usize>>,
    parameters: Vec<SlotId>,
    ids: BTreeMap<((BlockId, usize), State), BlockId>,
    pub(super) todo: std::collections::VecDeque<((BlockId, usize), State)>,
}
impl Blocks {
    /// Share a suffix as soon as the remaining recipes cannot refer to
    /// the differing slots. Keep every possible read through loop edges.
    pub(super) fn new(f: &Function, cleanup_types: &BTreeSet<TypeId>) -> Self {
        fn recipe(d: &Disposition, read: &mut impl FnMut(SlotId)) {
            match d {
                Disposition::Value { source, .. } => read(source.slot),
                Disposition::All(parts) => {
                    for part in parts {
                        recipe(part, read)
                    }
                }
                _ => {}
            }
        }
        fn visit(op: &Instruction, read: &mut impl FnMut(SlotId)) {
            use Instruction::*;
            match op {
                Evidence { values } => {
                    for (_, _, d) in values {
                        recipe(d, read)
                    }
                }
                Alias { source, .. } => read(source.slot),
                Compose { fields, .. }
                | CaptureDeferred {
                    captures: fields, ..
                } => {
                    for (_, p) in fields {
                        read(p.slot)
                    }
                }
                Call { arguments, .. } => {
                    for p in arguments {
                        read(p.slot)
                    }
                }
                AppendSequence { item, .. } => read(item.slot),
                Finalize {
                    source,
                    disposition,
                    ..
                }
                | Cleanup {
                    source,
                    disposition,
                    ..
                } => {
                    read(source.slot);
                    recipe(disposition, read);
                }
                Checkpoint { cancel, .. } | AwaitDeferred { cancel, .. } => {
                    if let AwaitDeferred { source, .. } = op {
                        read(source.slot);
                    }
                    for op in cancel {
                        visit(op, read);
                    }
                }
                _ => {}
            }
        }
        let mut reads = vec![BTreeMap::new(); f.blocks.len()];
        let mut parents = vec![vec![]; f.blocks.len()];
        for (bi, block) in f.blocks.iter().enumerate() {
            for (ii, loc) in block.instructions.iter().enumerate() {
                visit(&loc.instruction, &mut |slot| {
                    if f.types
                        .get(&slot)
                        .is_some_and(|ty| cleanup_types.contains(ty))
                    {
                        reads[bi].insert(slot, ii);
                    }
                });
            }
            let mut edge = |to: &BlockId| parents[to.0].push(bi);
            use Terminator::*;
            match &block.terminator {
                Return(Some(slot)) => {
                    reads[bi].insert(*slot, usize::MAX);
                }
                Jump(to) => edge(to),
                Branch { yes, no, .. }
                | Equal { yes, no, .. }
                | StringEqual { yes, no, .. }
                | Variant { yes, no, .. } => {
                    edge(yes);
                    edge(no);
                }
                SelectBinding { branches, fallback } => {
                    edge(fallback);
                    for (_, to) in branches {
                        edge(to);
                    }
                }
                Resume(targets) => {
                    for to in targets {
                        edge(to)
                    }
                }
                _ => {}
            }
        }
        let mut todo: Vec<_> = reads
            .iter()
            .enumerate()
            .flat_map(|(i, r)| r.keys().map(move |&s| (i, s)))
            .collect();
        while let Some((child, slot)) = todo.pop() {
            for &parent in &parents[child] {
                if reads[parent].insert(slot, usize::MAX).is_none() {
                    todo.push((parent, slot));
                }
            }
        }
        Self {
            reads,
            parameters: f.parameters.clone(),
            ..Default::default()
        }
    }

    pub(super) fn edge(&mut self, block: BlockId, state: &State) -> BlockId {
        self.at((block, 0), state)
    }
    pub(super) fn at(&mut self, cursor: (BlockId, usize), state: &State) -> BlockId {
        let (block, index) = cursor;
        let mut incoming = state.clone();
        let live = |slot: &SlotId| {
            self.reads[block.0]
                .get(slot)
                .is_some_and(|&last| last >= index)
        };
        // Returning a temporary parameter also publishes its cleanup changes.
        incoming.values.retain(|slot, tree| {
            live(slot) || (self.parameters.contains(slot) && tree.completed_anywhere())
        });
        let key = (cursor, incoming);
        if let Some(id) = self.ids.get(&key) {
            return *id;
        }
        let id = BlockId(self.ids.len());
        self.ids.insert(key.clone(), id);
        self.todo.push_back(key);
        id
    }
}
