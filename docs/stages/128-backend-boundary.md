# 128 — Executing validated bindings

The generated C++ interface consumes executable IR. Ownership validation
determines which transfers, masks and restorations are legal. Placement
determines the reserved slots and the possible result bindings. A live
descriptor carries its own bounded location. A call has no second array
of ownership arguments.

## Compile-time cleanup

The executable IR has a cleanup instruction exactly where an action must
run. The generated C++ holds bounded storage and immediate constants.
It has no per-value ownership bit, validity flag, entry ownership vector,
owner stack, drop list or evidence update. This supersedes older descriptions
of native disposition transport.

Consider a function that can return a new value or its input.

```corbo
fn choose(flag: bool, old: Item) Item
    from old {
    if flag {
        return Item::new(1);
    }
    return old;
}
```

When a caller discards the result, the fresh path needs `clean`. The other
path leaves `old` intact for its original owner's cleanup. Each distinct
return continuation is a terminal program counter. A call
with different successors resumes directly at the selected block, including
through a wrapper that puts both results under the same enum tag. This
uses the same continuation numbering as an await. No ownership flag is
stored on the result, and cleanup never compares addresses or replays the
branch expression. Ordinary single-exit direct calls keep their existing ABI.
The uniform callable adapter forwards the continuation to indirect callers.

### From proof to executable blocks

1. [Lowering](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/backend/lower.rs) consumes the converged body
   certificate, typed component paths, ordered callbacks and the memory
   plan. The body’s actual return edges determine continuations.
   The public contract alone may permit more results.
2. [Block construction](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/backend/cleanup_plan/blocks.rs) turns an
   acquired assignment into ordinary control flow. A single destination
   needs no search. Multiple possible cells use saved guards and the
   already evaluated receipt. Both retirement and replacement occur on
   the same selected edge. A missing target has no default write.
3. [Cleanup scheduling](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/backend/cleanup_plan.rs) resolves draft
   evidence simultaneously at each instruction. A sparse tree records
   differences from normal destruction at the compiler's current position.
   Only inputs that affect executable cleanup specialize an entry. Each
   distinct entry gets its own generated function with the ordinary calling
   convention. Recursive calls use a worklist. New exit recipes wake their
   callers, including recursive edges, until the worklist is empty.
4. A continuation is identified by its block, instruction offset and
   the remaining cleanup dependencies. A backward index includes reachable
   reads through loop back edges and cancellation. Successors share code
   once later instructions can no longer observe a difference. Seven
   successive two-way results in the regression need at most 15 blocks.
5. [Finalizer construction](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/backend/finalization.rs) removes
   empty actions transitively, including cycles with no cleanup work. A
   specialized finalizer keeps the original child order, active variant
   tests, region capacities and callback attachments. Growing sequences
   iterate the initialized prefix in reverse. The memory plan separately
   specifies reservation release.
6. Publication rejects unresolved recipes, including those for cancellation.
   Missing physical assignment witnesses are lowering
   errors. The [C++ emitter](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/backend/cpp.rs) receives ordinary
   operations, direct calls and control flow. It cannot evaluate evidence.

### Suspension and completion

PC zero denotes a future that has never been polled. Each pending await
or yield has its own continuation PC with the corresponding cancellation
instructions. A completed future retains its terminal PC when callers
need different continuations. A consuming wait reads it before taking
the result and releasing the frame. The runtime's drop reason already
distinguishes consumption from abandonment. A ready abandoned result runs
its terminal cleanup. Typed intermediate operands needed across suspension
are stored at evaluation and read at use. There are no separate `started`,
`taken`, cancellation-index or operand-liveness flags.

### Physical operands

An inline cell with its original bounded address has no runtime entry.
An external binding retains its actual stack, slot and exact bounds.
A constant carries its immediate bits. Equal scalar values cannot establish
a storage match. The trailing 32-bit field in `CorboOperand` and its alias
`CorboTaskResult` is reserved to preserve binary layout. The former
`definitive` field has been removed. Rebuild consumers that referenced it.

## Boundary audit

| Operation | Compiler guarantee | Remaining execution work |
| --- | --- | --- |
| Ordinary read or write | Position exists and its access mode is legal | Select an immediate or payload, check the actual bounded span and commit touched pages |
| Reserve and release | A reservation site does not overlap another live visit | Allocate, release executed reservations and reclaim eligible physical pages |
| `addrof` | Source denotes a valid nonconstant position | Install its existing bounded binding |
| Multiple return slots | The plan supplies the candidate slots | Compare actual stack and slot identities and release unselected slots |
| Provider construction | The constructor uses its prepared destination | Commit the initialized prefix only after construction completes |
| Program exit | Cleanup and release follow the saved plan | Runtime stack close owns the physical live-storage check |

Runtime input still determines arithmetic failures, bounds, capacity,
provider offsets, active variants, suspended continuations, task outcomes
and native resource errors. Keep checks at those boundaries. A conditional
assignment still needs the actual selected binding. The compiler must not
guess a target when the runtime representation cannot distinguish candidates.

## Native resource ownership

The current std native gate and channel share a native allocation across
independently destructible endpoints. Their counter controls deletion of
that allocation. The gate also survives a live guard. Removing this counter
while these endpoints can outlive their creator would leave dangling native
handles. It does not validate Corbo ownership. The proposed scoped
`MutexState` design in [STORAGE.md](../../specs/STORAGE.md) has a different
lifetime and does not require that counter. No change to those std APIs is
part of this pass. Async datastack holds and pins keep physical memory
mapped for executing workers and remain operational as well.

## Verification

Run `cargo test --locked --test backend` and `cargo test --locked --test runtime`.
The generated-output tests inspect the C++ and the published IR. In the
same-tag enum test both returns select `Wrap::Value`. Only one path needs
cleanup at the caller. The test checks the continuation, excludes a
binding comparison for cleanup and checks both native destruction traces. Native
traces cover the same retained helper called with different payloads,
function values, conditional nested results, assignment through a getter,
recursive sequences, unstarted and suspended futures, completion and
restitution. Empty transitive finalizers must disappear. The native CMake
suite separately runs the C ABI client and the runtime tests.
