# 128 — Executing validated bindings

The generated C++ interface consumes executable IR. Ownership validation
determines which transfers, masks and restorations are legal. Placement
determines the reserved slots and the possible result bindings. A live
descriptor carries its own bounded location. A call has no second array
of ownership arguments.

## Cleanup inputs

An ordinary binding already carries the finalization disposition selected
by its producer. A function can receive either a definitive component or
a component that must be restituted on the executed path. Generated code
uses the delivered disposition to select the planned finalization. It does
not infer legality or rebuild owner stacks.

- `Disposition::Definitive` is a saved constant. Emit the planned cleanup
  directly or omit it, retaining any runtime variant guards. Only dynamic
  witnesses need sampling before a group of binding changes. `Disposition::Value`
  reads the selected binding under the saved variant guards.
- `Disposition::Input` indexes a function-local entry value. Lowering
  interns only inputs referenced by the function's cleanup or evidence
  instructions. It resolves each slot and component path in the callee.
  An incoming flag already at its destination requires no write.
- Entry values are sampled before any instruction can replace the argument.
  A suspended function stores only those requested decisions in its
  generated state on first poll. Cancellation before first poll finalizes
  the captures directly. Later cancellation uses the saved decisions.
- Direct calls, callable adapters, async creation and cleanup callbacks
  use the same binding convention. Rebuild generated C++ and native
  harnesses together. The public native runtime C ABI is unchanged.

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
`MutexState` design in [STORAGE.md](../../STORAGE.md) has a different
lifetime and does not require that counter. No change to those std APIs is
part of this pass. Async datastack holds and pins keep physical memory
mapped for executing workers and remain operational as well.

## Verification

Run `cargo test --locked --test backend` for generated calling conventions,
conditional restitution, selected storage release, constructor placement,
cleanup traces, cancellation and dynamic failures. `cargo test --locked
--test runtime` independently exercises native bounds, commitment and
release. The emitted-code regression
`generated_bindings_carry_cleanup_without_a_second_ownership_abi` checks
the absence of duplicate validation and verifies one cleanup of a retained
capture in a never-started future.
