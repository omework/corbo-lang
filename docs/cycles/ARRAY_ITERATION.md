# Iterator and array loops

[Stage 27](../stages/27-value-protocols.md#iteration-and-bindings) describes
the protocol. The existing member, call and loop syntax passes through the
normal CST and AST. The package loader makes the std array factory available
for explicit and implicit calls without adding a caller-visible import.

## What changes during validation

- A factory receiver is evaluated once. Its temporary cursor is finalized
  on exit. Direct iteration advances the original receiver, so a second
  loop over that receiver resumes after a break.
- The [std cursor](../../stdlib/src/array/iter.crb) holds the array with a
  scoped Handle and tests its position against the initialized length.
  A usize comparison against a fixed zero extent records its known truth
  after evaluation of both operands. The unreachable step never selects
  an element. Direct out-of-bounds indexing remains an error.
- The step uses the existing enum test and extraction. A temporary scoped
  membership on the wrapper protects the selected target until the item
  is restored. The source stays masked until the cursor ends.
- A typed target can transport the original growing prefix into a different
  callable. Dynamic selection still rejects separately tracked contents
  and scoped items. A whole-source result membership and its originating
  input must agree on storage identity and intersecting guards. The proof
  keeps the callee's selected component path under that exact parent.
- The cursor and step result have distinct flow origins in the suspension
  inventory. The existing plan, executable IR and C++ call and cleanup
  machinery retain their normal responsibilities.

## Reproduction

Run from the repository root with the matching std checkout.

```sh
cargo test --locked --lib next_alone_binds
cargo test --locked --test packages scoped_handles::iteration
python3 scripts/stdlib_docs.py --check
```

The [type tests](../../compiler/src/value_typer/tests.rs) check receiver
identity, generic constraints, the question payload and malformed methods.
The [package tests](../../tests/packages.rs) build and execute Corbo clients
that return 42. They cover factory precedence, explicit advancement followed
by a loop, direct resumption, suspension, empty and initialized arrays,
in-place struct updates and early cleanup. The cleanup trace must be exactly
`CC` for two elements. Negative clients reject direct array `next()`,
arguments to its factory, simultaneous acquisitions, retention, read-only
mutation, scope escape and sending a suspended cursor holding a Handle.

The full debug run with `RUSTFLAGS=-Dwarnings` and
`cargo test --offline --locked --no-fail-fast` passed 2,123 tests with
zero failures or ignored tests. This includes all 192 backend tests and
108 package tests. The generated std documentation check passed.

## Dispatcher example

This standalone client built and returned 42. A successful read of the last
slot after the loop exercises both the initialized extent and restitution.

```corbo
enum SlotState { Unallocated, Available, Busy, Consumed }
struct Slot {
    position: usize;
    state: SlotState;
    new() { self.position = 0; self.state = SlotState::Available; }
}
struct Dispatcher {
    buffer: [Slot; 16];
    new() { self.buffer = [Slot::new(); 16]; }
    fn check(self) usize {
        for slot in self.buffer {
            match slot.state {
                SlotState::Available => { slot.position += 1; },
                _ => {}
            }
        }
        return self.buffer[15].position + 41;
    }
}
fn main() i64 {
    let d = Dispatcher::new();
    if d.check() == 42 { return 42; }
    return 0;
}
```

The [placement fix](../ISSUES.md#repeated-enum-field-replacement) also
allows `slot.state = SlotState::Busy;` on each yielded slot. Each write
uses that slot's own tag storage. The next iteration selects its own slot.
