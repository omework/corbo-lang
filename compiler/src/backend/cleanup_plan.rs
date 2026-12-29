//! Compile the saved cleanup recipes while the value flow is still available.
//! No ownership rules are evaluated here. The proof already chose the effects.
//! A place retains only deviations from its type's ordinary destruction plan.
//!
//! First resolve writes to getter results into ordinary CFG edges. Then
//! specialize each reachable body on the incoming cleanup recipes. Calls
//! initially have no known exits. Each newly reachable exit schedules the
//! callers that depend on it, including back edges in recursive groups.
//! Only unconditional cleanup and real discriminator tests reach emission.
mod blocks;
use super::*;
use crate::types::TypeId;
use blocks::Blocks;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct Field(TypeId, u64, Option<u64>);

impl From<&ComponentLayout> for Field {
    fn from(cell: &ComponentLayout) -> Self {
        Self(
            cell.ty,
            cell.offset,
            cell.sequence.as_ref().map(|s| s.index),
        )
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Tree {
    /// This path has no destruction action. Its contents can still be
    /// projected into a different binding with its own cleanup recipe.
    skip: bool,
    /// Selects the ordinary cleanup entry after an explicit required call.
    completed: bool,
    /// Local restitution destination of an acquisition. Keeping this on
    /// the projection lets a bound method carry its receiver through Compose.
    receipt: Option<(SlotId, Vec<Field>)>,
    fields: BTreeMap<Field, Tree>,
    /// Compiled future body whose exit numbers an await will resume.
    deferred: Option<usize>,
}

impl Tree {
    fn get(&self, path: &[ComponentLayout]) -> Option<&Self> {
        path.iter()
            .try_fold(self, |tree, field| tree.fields.get(&field.into()))
    }

    fn set(&mut self, path: &[ComponentLayout], value: Self) {
        let Some((field, tail)) = path.split_first() else {
            *self = value;
            return;
        };
        let key = Field::from(field);
        let child = self.fields.entry(key).or_default();
        child.set(tail, value);
        if child.empty() {
            self.fields.remove(&key);
        }
    }

    fn prune(&mut self, cleanup_types: &BTreeSet<TypeId>) {
        // Slot coordinates belong exclusively to this activation.
        self.receipt = None;
        self.fields.retain(|field, tree| {
            if !cleanup_types.contains(&field.0) {
                return false;
            }
            tree.prune(cleanup_types);
            !tree.empty()
        });
    }

    fn completed_anywhere(&self) -> bool {
        self.completed || self.fields.values().any(Tree::completed_anywhere)
    }

    fn empty(&self) -> bool {
        !self.skip
            && !self.completed
            && self.receipt.is_none()
            && self.fields.is_empty()
            && self.deferred.is_none()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct State {
    values: BTreeMap<SlotId, Tree>,
}

/// A synchronous return can affect the receiver's next cleanup even when
/// it returns unit. Keep these changes on the same exit as its result.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Exit {
    result: Tree,
    completed: Vec<(usize, Vec<Field>)>,
}

impl Tree {
    fn collect(&self, index: usize, path: &mut Vec<Field>, exit: &mut Exit) {
        if self.completed {
            exit.completed.push((index, path.clone()));
        }
        for (&field, child) in &self.fields {
            path.push(field);
            child.collect(index, path, exit);
            path.pop();
        }
    }
}

impl State {
    fn get(&self, place: &Place) -> Option<&Tree> {
        self.values.get(&place.slot)?.get(&place.fields)
    }

    fn tree(&self, place: &Place) -> Tree {
        self.get(place).cloned().unwrap_or_default()
    }

    fn set(&mut self, place: &Place, value: Tree) {
        let root = self.values.entry(place.slot).or_default();
        root.set(&place.fields, value);
        if root.empty() {
            self.values.remove(&place.slot);
        }
    }

    // A temporary receiver may itself be a projection of another receipt.
    // These are draft instruction coordinates only, never native addresses.
    fn finish(&mut self, place: &Place, suffix: &[Field]) {
        let mut slot = place.slot;
        let mut path: Vec<_> = place.fields.iter().map(Field::from).collect();
        path.extend_from_slice(suffix);
        let mut visited = BTreeSet::new();
        while visited.insert(slot) {
            let mut tree = self.values.entry(slot).or_default();
            let mut destination = tree.receipt.clone().map(|r| (r, 0));
            for (index, &part) in path.iter().enumerate() {
                tree = tree.fields.entry(part).or_default();
                if let Some(receipt) = &tree.receipt {
                    destination = Some((receipt.clone(), index + 1));
                }
            }
            tree.completed = true;
            let Some(((source, mut fields), offset)) = destination else {
                break;
            };
            fields.extend_from_slice(&path[offset..]);
            slot = source;
            path = fields;
        }
    }

    fn resume(&mut self, exit: &Exit, place: &Place, arguments: &[Place]) {
        self.set(place, exit.result.clone());
        for (index, path) in &exit.completed {
            if let Some(input) = arguments.get(*index) {
                self.finish(input, path);
            }
        }
    }

    fn resolve(&self, d: &Disposition, inputs: &[bool]) -> Disposition {
        use Disposition::*;
        match d {
            Value { source, .. } => Definitive(!self.get(source).is_some_and(|v| v.skip)),
            Input(i) => Definitive(inputs[*i]),
            All(parts) => {
                let mut remaining = vec![];
                for part in parts {
                    match self.resolve(part, inputs) {
                        Definitive(false) => return Definitive(false),
                        Definitive(true) => {}
                        test => remaining.push(test),
                    }
                }
                match remaining.len() {
                    0 => Definitive(true),
                    1 => remaining.pop().unwrap(),
                    _ => All(remaining),
                }
            }
            Selected { .. } | Definitive(_) => d.clone(),
        }
    }

    fn fixed(&self, d: &Disposition, inputs: &[bool]) -> Result<bool, String> {
        match self.resolve(d, inputs) {
            Disposition::Definitive(result) => Ok(result),
            _ => Err("expected a resolved cleanup input".into()),
        }
    }

    fn apply(&mut self, i: &Instruction, inputs: &[bool]) -> Result<(), String> {
        use Instruction::*;
        match i {
            Evidence { values } => {
                // All sources belong to the same instruction entry.
                let edits = values
                    .iter()
                    .map(|(target, _, mode)| self.fixed(mode, inputs).map(|keep| (target, keep)))
                    .collect::<Result<Vec<_>, _>>()?;
                for (target, keep) in edits {
                    let mut tree = self.tree(target);
                    tree.skip = !keep;
                    self.set(target, tree);
                }
            }
            Alias {
                target,
                source,
                definitive,
            } => {
                let mut tree = self.tree(source);
                if let Some(keep) = definitive {
                    tree.skip = !keep;
                }
                self.set(target, tree);
            }
            Constant {
                target, definitive, ..
            } => {
                self.set(
                    &Place::whole(*target),
                    Tree {
                        skip: !definitive,
                        ..Default::default()
                    },
                );
            }
            Compose { target, fields, .. } => {
                let mut result = Tree::default();
                for (field, source) in fields {
                    result.set(std::slice::from_ref(field), self.tree(source));
                }
                self.set(&Place::whole(*target), result);
            }
            Initialize { target, fields } => {
                let mut tree = self.tree(target);
                for field in fields {
                    tree.fields.remove(&field.into());
                }
                self.set(target, tree);
            }
            Vacant(target)
            | BindStorage { target, .. }
            | Value { target, .. }
            | Copy { target, .. }
            | String { target, .. }
            | View { target, .. }
            | SequenceQuery { target, .. }
            | SequenceElement { target, .. }
            | AddressOf { target, .. }
            | ValueOf { output: target, .. }
            | ByteRange { output: target, .. } => {
                self.values.remove(target);
            }
            AppendSequence {
                stored, item, copy, ..
            } => {
                let tree = if copy.is_some() {
                    Tree::default()
                } else {
                    self.tree(item)
                };
                self.set(&Place::whole(*stored), tree);
            }
            _ => {}
        }
        Ok(())
    }
}

/// Keep the declared field order, variant tests and callback attachments.
/// Intern each distinct list of actual destruction operations once.
struct Destructors {
    functions: Vec<Finalizer>,
    by_type: BTreeMap<TypeId, usize>,
    next: usize,
    /// Cleanup function → same ABI, entering after the required prefix.
    after_required: BTreeMap<usize, usize>,
}

impl Destructors {
    fn new(functions: Vec<Finalizer>) -> Self {
        let next = functions.iter().map(|f| f.id + 1).max().unwrap_or_default();
        let by_type = functions
            .iter()
            .enumerate()
            .map(|(i, f)| (f.ty, i))
            .collect();
        Self {
            functions,
            by_type,
            after_required: BTreeMap::new(),
            next,
        }
    }

    fn select(&mut self, ty: TypeId, value: &Tree) -> Option<usize> {
        if value.skip {
            return None;
        }
        let mut f = self.functions[*self.by_type.get(&ty)?].clone();
        if value.completed
            && let Some(cleanup) = &mut f.cleanup
            && let Some(&next) = self.after_required.get(&cleanup.function)
        {
            cleanup.function = next;
        } else if value.fields.is_empty() {
            return Some(f.id);
        }
        f.children.clear();
        let fields = std::mem::take(&mut f.fields);
        for (field, guard) in fields {
            let child = value.fields.get(&Field::from(&field));
            let plan = match child {
                Some(tree) => self.select(field.ty, tree),
                None => Some(field.ty.index()),
            };
            if let Some(id) = plan {
                f.fields.push((field, guard));
                f.children.push(id);
            }
        }
        if f.fields.is_empty() && f.sequence.is_none() && f.cleanup.is_none() && !f.deferred {
            return None;
        }
        if let Some(existing) = self.functions.iter().find(|other| {
            other.ty == ty
                && other.cleanup == f.cleanup
                && other.fields == f.fields
                && other.children == f.children
        }) {
            return Some(existing.id);
        }
        f.id = self.next;
        self.next += 1;
        let id = f.id;
        self.functions.push(f);
        Some(id)
    }

    /// Convert a proof-selected action into an unconditional operation, an
    /// operation on the selected physical binding, or no operation at all.
    fn cleanup(&mut self, state: &State, inputs: &[bool], op: &mut Instruction) -> bool {
        let mode = match op {
            Instruction::Cleanup {
                callee,
                source,
                disposition,
                ..
            } => {
                if state.get(source).is_some_and(|t| t.completed)
                    && let Some(&next) = self.after_required.get(callee)
                {
                    *callee = next;
                }
                disposition
            }
            Instruction::Finalize {
                source,
                ty,
                plan,
                disposition,
                ..
            } => {
                let mut tree = state.tree(source);
                // The callback guards already include this root's disposition.
                tree.skip = false;
                let Some(id) = self.select(*ty, &tree) else {
                    return false;
                };
                *plan = id;
                disposition
            }
            _ => return true,
        };
        *mode = state.resolve(mode, inputs);
        !matches!(mode, Disposition::Definitive(false))
    }
}

/// Specialize only on inputs which can change emitted actions. Parameters
/// without observable cleanup are absent from this key.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Entry {
    function: usize,
    arguments: State,
}

struct Planner<'a> {
    originals: &'a [Function],
    cleanup_types: BTreeSet<TypeId>,
    destructors: Destructors,
    entries: Vec<Entry>,
    ids: BTreeMap<Entry, usize>,
    exits: Vec<Vec<Exit>>,
    required: BTreeSet<usize>,
    callers: Vec<BTreeSet<usize>>,
    pending: BTreeSet<usize>,
    compiled: Vec<Option<Function>>,
}

impl Planner<'_> {
    fn intern(&mut self, function: usize, values: Vec<Tree>) -> usize {
        let f = &self.originals[function];
        let mut arguments = State::default();
        for (slot, mut tree) in f.parameters.iter().zip(values) {
            if !self.cleanup_types.contains(&f.types[slot]) {
                continue;
            }
            if let Some(a) = f.access.acquisitions.iter().find(|a| a.slot == *slot) {
                tree.skip = !a.contract.retain;
            }
            tree.prune(&self.cleanup_types);
            if !tree.empty() {
                arguments.values.insert(*slot, tree);
            }
        }
        let entry = Entry {
            function,
            arguments,
        };
        if let Some(id) = self.ids.get(&entry) {
            return *id;
        }
        let id = self.entries.len();
        self.ids.insert(entry.clone(), id);
        self.entries.push(entry);
        self.exits.push(vec![]);
        self.callers.push(BTreeSet::new());
        self.compiled.push(None);
        self.pending.insert(id);
        id
    }

    fn successors(
        &mut self,
        caller: usize,
        callee: usize,
        output: SlotId,
        arguments: &[Place],
        state: &mut State,
        blocks: &mut Blocks,
        cursor: (BlockId, usize),
    ) -> Result<Option<Terminator>, String> {
        self.callers[callee].insert(caller);
        let exits = &self.exits[callee];
        let place = Place::whole(output);
        match exits.as_slice() {
            [] => return Ok(Some(Terminator::Unreachable)),
            [only] => {
                state.resume(only, &place, arguments);
                return Ok(None);
            }
            _ => {}
        }
        let mut destinations = Vec::new();
        let before = state.clone();
        for exit in exits {
            let mut branch = before.clone();
            branch.resume(exit, &place, arguments);
            destinations.push(blocks.at(cursor, &branch));
        }
        // If the result cannot change any subsequent operation, all
        // arms already share a continuation. Do not emit a selector.
        if destinations.iter().all(|target| *target == destinations[0]) {
            return Ok(Some(Terminator::Jump(destinations[0])));
        }
        // Both synchronous and deferred calls resume on the actual exit.
        // Never reconstruct the taken edge from the returned payload.
        Ok(Some(Terminator::Resume(destinations)))
    }

    fn compile(&mut self, id: usize) -> Result<(), String> {
        let entry = self.entries[id].clone();
        let f = &self.originals[entry.function];
        let mut result = f.clone();
        let mut start = entry.arguments;
        let inputs = f
            .cleanup_inputs
            .iter()
            .map(|d| start.fixed(d, &[]))
            .collect::<Result<Vec<_>, _>>()?;
        for op in &f.entry_metadata {
            start.apply(op, &inputs)?;
        }
        result.types.clear();
        result.entry_metadata.clear();
        result.cleanup_inputs.clear();
        if let Some(deferred) = &mut result.deferred {
            for (field, slot) in deferred.captures.iter().zip(&f.parameters).rev() {
                let tree = start.tree(&Place::whole(*slot));
                if let Some(plan) = self.destructors.select(field.ty, &tree) {
                    deferred.unstarted.push((field.clone(), plan));
                }
            }
        }
        result.blocks.clear();
        let mut blocks = Blocks::new(f, &self.cleanup_types);
        let lifecycle = !self.destructors.after_required.is_empty();
        if self.required.contains(&entry.function) {
            start.finish(&Place::whole(f.parameters[0]), &[]);
        }
        result.entry = blocks.edge(f.entry, &start);
        // Recursive edges only add possible exits. Never renumber an
        // earlier continuation when a later fixed-point round finds more.
        let mut returns = self.exits[id].clone();
        'walk: while let Some(((original, offset), mut state)) = blocks.todo.pop_front() {
            let block = &f.blocks[original.0];
            let mut instructions = vec![];
            let mut term = block.terminator.clone();
            let mut before_await = None;
            for (ii, loc) in block.instructions.iter().enumerate().skip(offset) {
                use Instruction::*;
                let mut next = loc.clone();
                let op = &mut next.instruction;
                match op {
                    Call {
                        callee,
                        descriptor,
                        output,
                        arguments,
                        ..
                    } => {
                        let args = arguments.iter().map(|p| state.tree(p)).collect();
                        *callee = self.intern(*callee, args);
                        // A descriptor names the unspecialized adapter. Its
                        // captured environment is already an explicit argument.
                        if descriptor.is_some() && *callee >= self.originals.len() {
                            *descriptor = None;
                            arguments.truncate(
                                self.originals[self.entries[*callee].function]
                                    .parameters
                                    .len(),
                            );
                        }
                        if let Some(exit) = self.successors(
                            id,
                            *callee,
                            *output,
                            arguments,
                            &mut state,
                            &mut blocks,
                            (original, ii + 1),
                        )? {
                            instructions.push(next);
                            result.blocks.push(Block {
                                instructions,
                                terminator: exit,
                            });
                            continue 'walk;
                        }
                    }
                    CaptureDeferred {
                        target,
                        callee,
                        captures,
                        ..
                    } => {
                        let args = captures.iter().map(|(_, p)| state.tree(p)).collect();
                        *callee = self.intern(*callee, args);
                        let mut tree = Tree {
                            deferred: Some(*callee),
                            ..Default::default()
                        };
                        for (field, source) in captures {
                            tree.set(std::slice::from_ref(field), state.tree(source));
                        }
                        state.set(&Place::whole(*target), tree);
                    }
                    AwaitDeferred {
                        source,
                        output,
                        callee,
                        cancel,
                        suspend,
                    } => {
                        if *suspend {
                            *cancel = before_await.take().ok_or("missing await suspension plan")?;
                        }
                        let child = state
                            .get(source)
                            .and_then(|t| t.deferred)
                            .unwrap_or(*callee);
                        // A joined or awaited body restitutes its temporary
                        // inputs through the frame's saved capture projections.
                        let mut arguments = vec![];
                        if lifecycle && let Some(deferred) = &self.originals[*callee].deferred {
                            for field in &deferred.captures {
                                let mut input = source.clone();
                                input.fields.push(field.clone());
                                arguments.push(input);
                            }
                        }
                        if let Some(exit) = self.successors(
                            id,
                            child,
                            *output,
                            &arguments,
                            &mut state,
                            &mut blocks,
                            (original, ii + 1),
                        )? {
                            instructions.push(next);
                            result.blocks.push(Block {
                                instructions,
                                terminator: exit,
                            });
                            continue 'walk;
                        }
                    }
                    Checkpoint { cancel, yielding } => {
                        cancel.retain_mut(|i| self.destructors.cleanup(&state, &inputs, i));
                        if !*yielding {
                            before_await = Some(std::mem::take(cancel));
                            continue;
                        }
                    }
                    Finalize { .. } | Cleanup { .. } => {
                        if !self.destructors.cleanup(&state, &inputs, op) {
                            continue;
                        }
                    }
                    _ => {
                        state.apply(op, &inputs)?;
                        if lifecycle
                            && let Alias {
                                target,
                                source,
                                definitive: Some(false),
                            } = op
                            && target.slot != source.slot
                        {
                            let mut tree = state.tree(target);
                            tree.receipt.get_or_insert_with(|| {
                                (source.slot, source.fields.iter().map(Field::from).collect())
                            });
                            state.set(target, tree);
                        }
                        if matches!(op, Evidence { .. } | Vacant(_)) {
                            state.values.retain(|slot, _| {
                                f.types
                                    .get(slot)
                                    .is_some_and(|t| self.cleanup_types.contains(t))
                            });
                            continue;
                        }
                    }
                }
                instructions.push(next);
            }
            match &mut term {
                Terminator::Jump(to) => *to = blocks.edge(*to, &state),
                Terminator::Branch { yes, no, .. }
                | Terminator::Equal { yes, no, .. }
                | Terminator::StringEqual { yes, no, .. }
                | Terminator::Variant { yes, no, .. } => {
                    *yes = blocks.edge(*yes, &state);
                    *no = blocks.edge(*no, &state);
                }
                Terminator::Return(_) | Terminator::ReturnScalar { .. } => {
                    let mut tree = match term {
                        Terminator::Return(Some(slot))
                            if f.types
                                .get(&slot)
                                .is_some_and(|ty| self.cleanup_types.contains(ty)) =>
                        {
                            state.tree(&Place::whole(slot))
                        }
                        _ => Tree::default(),
                    };
                    tree.prune(&self.cleanup_types);
                    let mut completion = Exit {
                        result: tree,
                        ..Default::default()
                    };
                    if lifecycle {
                        for (index, &slot) in f.parameters.iter().enumerate() {
                            if let Some(input) = state.values.get(&slot) {
                                input.collect(index, &mut vec![], &mut completion);
                            }
                        }
                    }
                    let exit = returns
                        .iter()
                        .position(|t| t == &completion)
                        .unwrap_or_else(|| {
                            returns.push(completion);
                            returns.len() - 1
                        });
                    result.exits.insert(BlockId(result.blocks.len()), exit);
                }
                Terminator::SelectBinding { branches, fallback } => {
                    for (_, to) in branches {
                        *to = blocks.edge(*to, &state);
                    }
                    *fallback = blocks.edge(*fallback, &state);
                }
                Terminator::Resume(_)
                | Terminator::GuaranteeFailed(_)
                | Terminator::Unreachable => {}
            }
            result.blocks.push(Block {
                instructions,
                terminator: term,
            });
        }
        if let Some(deferred) = &mut result.deferred {
            deferred.abandoned = returns
                .iter()
                .map(|exit| self.destructors.select(deferred.return_type, &exit.result))
                .collect();
        }
        if result.deferred.is_none() && returns.len() <= 1 {
            result.exits.clear();
        }
        if self.exits[id] != returns {
            self.exits[id] = returns;
            self.pending.extend(&self.callers[id]);
        }
        self.compiled[id] = Some(result);
        Ok(())
    }
}

pub(super) fn schedule(
    program: &crate::Program,
    functions: &mut Vec<Function>,
    finalizers: &mut Vec<Finalizer>,
) -> Result<(), String> {
    let effects = program.ownership().unwrap().effects();
    let layouts = &program.memory().unwrap().layouts;
    let mut cleanup_types: BTreeSet<_> = layouts
        .iter()
        .filter_map(|(ty, _)| {
            (effects.cleanup(ty).is_some()
                || matches!(program.types().get(ty), Some(crate::types::Type::Future(_))))
            .then_some(ty)
        })
        .collect();
    cleanup_types.extend(finalizers.iter().map(|f| f.ty));
    loop {
        let n = cleanup_types.len();
        for (ty, layout) in layouts.iter() {
            if layout
                .fields
                .values()
                .any(|field| cleanup_types.contains(&field.ty))
            {
                cleanup_types.insert(ty);
            }
        }
        if n == cleanup_types.len() {
            break;
        }
    }
    for function in functions.iter_mut() {
        blocks::lower_assignments(function);
    }
    let mut destructors = Destructors::new(std::mem::take(finalizers));
    let mut required = BTreeSet::new();
    if !effects.required_prefixes.is_empty() {
        for id in 0..functions.len() {
            let f = &functions[id];
            if effects.required_prefixes.values().any(|key| key == &f.key) {
                required.insert(id);
            }
            if effects.required_prefixes.contains_key(&f.key) {
                let Terminator::Jump(next) = f.blocks[f.entry.0].terminator else {
                    return Err("required cleanup prefix lost its continuation".into());
                };
                let mut ordinary = f.clone();
                ordinary.entry = next;
                destructors.after_required.insert(id, functions.len());
                functions.push(ordinary);
            }
        }
    }
    let mut planner = Planner {
        originals: functions,
        cleanup_types,
        destructors,
        required,
        entries: vec![],
        ids: BTreeMap::new(),
        pending: BTreeSet::new(),
        exits: vec![],
        callers: vec![],
        compiled: vec![],
    };
    for index in 0..functions.len() {
        planner.intern(
            index,
            vec![Tree::default(); functions[index].parameters.len()],
        );
    }
    while let Some(id) = planner.pending.pop_last() {
        planner.compile(id)?;
    }
    // Publication is the boundary. The emitter has no interpretation of
    // disposition inputs or ownership edits, including in cancellation.
    fn checked(op: &Instruction) -> bool {
        match op {
            Instruction::Finalize { disposition, .. }
            | Instruction::Cleanup { disposition, .. } => {
                *disposition == Disposition::Definitive(true)
            }
            Instruction::Checkpoint { cancel, .. } | Instruction::AwaitDeferred { cancel, .. } => {
                cancel.iter().all(checked)
            }
            Instruction::AssignSelected { .. }
            | Instruction::Evidence { .. }
            | Instruction::Vacant(_) => false,
            _ => true,
        }
    }
    for f in planner.compiled.iter().flatten() {
        for loc in f.blocks.iter().flat_map(|b| &b.instructions) {
            if !checked(&loc.instruction) {
                return Err(format!(
                    "unresolved cleanup at {:?} in {:?}",
                    loc.node, f.key
                ));
            }
        }
    }
    *finalizers = planner.destructors.functions;
    *functions = planner
        .compiled
        .into_iter()
        .map(|f| f.expect("all entries planned"))
        .collect();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simultaneous_edits_read_the_same_instruction_entry() {
        let first = Place::whole(SlotId(0));
        let second = Place::whole(SlotId(1));
        let mut state = State::default();
        state.set(
            &first,
            Tree {
                skip: true,
                ..Tree::default()
            },
        );
        let read = |source: &Place| Disposition::Value {
            source: source.clone(),
            guards: vec![],
        };
        let swap = Instruction::Evidence {
            values: vec![
                (first.clone(), vec![], read(&second)),
                (second.clone(), vec![], read(&first)),
            ],
        };
        state.apply(&swap, &[]).unwrap();
        assert!(state.get(&first).is_none());
        assert!(state.tree(&second).skip);
        assert!(state.fixed(&Disposition::Input(0), &[true]).unwrap());
    }

    #[test]
    fn one_restituted_child_does_not_remove_its_sibling_or_the_parent_callback() {
        let child = TypeId::new(0);
        let parent = TypeId::new(1);
        let field = |offset| ComponentLayout {
            ty: child,
            offset,
            layout: Layout { size: 8, align: 8 },
            inline: true,
            sequence: None,
        };
        let callback = |ty: TypeId| Finalizer {
            id: ty.index(),
            children: vec![],
            deferred: false,
            ty,
            cleanup: Some(FinalizerCleanup {
                function: ty.index(),
                attachments: vec![],
            }),
            fields: vec![],
            sequence: None,
        };
        let mut both = callback(parent);
        both.fields = vec![(field(8), None), (field(0), None)];
        both.children = vec![0, 0];
        let mut plans = Destructors::new(vec![callback(child), both]);
        let mut value = Tree::default();
        value.set(
            &[field(8)],
            Tree {
                skip: true,
                ..Tree::default()
            },
        );
        let selected = plans.select(parent, &value).unwrap();
        assert_eq!(plans.select(parent, &value), Some(selected));
        let plan = plans.functions.iter().find(|f| f.id == selected).unwrap();
        assert_eq!(plan.fields, [(field(0), None)]);
        assert_eq!(plan.children, [0]);
        assert_eq!(plan.cleanup.as_ref().unwrap().function, 1);
        assert_eq!(plans.functions[1].fields.len(), 2);
    }
}
