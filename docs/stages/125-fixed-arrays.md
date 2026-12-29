# 125 — Fixed-size arrays

`[T; N]` owns exactly `N` inline values. Its type includes the count. `[T]` keeps
its growing descriptor and separately reserved backing region. The two forms
do not convert implicitly.

```corbo
const WIDTH: usize = 2 * u32::SIZE;

struct Item {
    id: i64;

    new(counter: i64) {
        counter += 1;
        self.id = counter;
    }
}

fn main() i64 {
    let bytes: [u8; WIDTH] = [0; WIDTH];
    let offsets = [0, 2, 4];
    let counter = 0;
    let items = [Item::new(counter); 3];

    bytes[7] = 42;
    return items[0].id * 100 + items[1].id * 10 + items[2].id;
}
```

The result is 123. The constructor runs three times with the same counter,
each time creating a distinct item. A zero repeat type-checks its initializer
and performs zero evaluations. `[]` needs context to determine its item type.

## Pipeline

1. `SEQUENCE_TYPE` preserves the optional count expression. `array_expression`
   parses a list or a repeated expression. The AST retains one child per
   written initializer, plus the optional repeat count. All have source
   locations, scopes and identities.
2. Name resolution binds the count's dependencies. Declaration typing needs
   the count before interning `Type::Array(element, length)`. The extent
   evaluator uses the checked integer operations from constant evaluation
   and the compiler ABI for primitive layout properties. It follows named
   constant declarations with cycle detection and caches dependency values
   during an evaluation. Underflow, overflow, division by zero and invalid
   shifts fail before expansion. Ordinary numeric typing still checks the
   count as `usize`. General constant publication stays after memory planning.
3. Inference unifies list items with one element slot. Context can flow
   through indexing, assignments, generics and calls. The type constructor
   must agree on length before it can unify its child. A `usize` subscript
   selects the element type. `len()` and `capacity()` are read queries and
   both return `N`. `push` and `drop_last` have no fixed-array implementation.
4. Execution flow evaluates each initializer in ascending index order.
   Repetition reuses the source node with fresh execution slots and call
   occurrences. The shared aggregate operation installs definitive contents
   under `Component::Index(i)`. Ordinary scalar places are copied. Repeating
   a move of one non-scalar owner fails on its second use. A failed
   initialization follows the existing exit and cleanup flow for temporaries.
5. The ownership engine freezes the receiver before evaluating the index.
   A known index selects one existing position. A dynamic index uses
   alternative guards over those same positions, so it cannot hide an
   overlap behind a fresh projection. Temporary acquisitions mask the
   selected positions until restitution. A permanent move out of an
   element is rejected. For `leaves data - [i]` the body proves the
   selection path. Each call binds the known key to that exact array
   parent. Other formal witnesses remain in the body proof and have no
   actual binding on an incompatible call.
6. Memory planning uses ordinary aggregate layout, stable construction
   destinations and component cleanup. Elements occupy successive aligned
   cells. An empty array keeps its element alignment. The layout has no
   array header or separate reservation for the cells. An element's own
   descriptor or backing region follows its existing type rules.
7. Executable IR carries the validated extent and item layout. The C++
   backend checks the index against the extent before calculating a byte
   offset. It accesses the existing bounded component. Dynamic overflow
   stops execution. Fixed-length queries use the saved count and never load
   descriptor bytes. Cleanup follows the shared aggregate finalizer.

## Implementation boundaries

- Extents support integer constant expressions, named integer constants
  and primitive layout queries available during declaration typing. A count
  depending on a later nominal or specialized layout is diagnosed. The
  final layout pass can still answer `[T; N]::SIZE` and `[T; N]::ALIGN`.
- The current implementation expands construction and ownership positions per
  item. The compiler rejects expansions above 65,536 inline component nodes
  per array shape before materializing them. Normal flow and proof budgets
  also apply. Large repetitions can be expensive well below that ceiling.
- The new primitive selection is `array[i]`. Existing growing byte ranges
  keep their own descriptor semantics. No array-to-growing conversion or
  new range result type is introduced.

## Regression coverage and fixes

- An inferred array's numeric defaults could reach an index first. The
  value pass now constrains subscript slots before defaulting, leaving the
  earlier expression pass free to publish pending member and index work.
- A keyed call selecting one cell previously required caller bindings for
  every index the callee could return. Only the verified parent path and
  substituted key can rule out a formal cell at that invocation.
- Wide aggregates compared each storage identity to every preceding one.
  Composition now checks each identity against the union of its earlier
  guards. Mutually exclusive uses remain legal.
- `compiler/src/ast/builder/tests.rs` checks retained syntax. `compiler/src/memory/tests.rs`
  contrasts inline and region layouts in one struct. `tests/diagnostics.rs`
  exercises rejected programs through the CLI. `tests/support/backend_arrays.rs`
  builds and runs source programs, including constructor and cleanup traces,
  nested arrays, generic calls, restitution, keyed selections and fatal bounds.

## Iteration

`for slot in self.buffer` and `self.buffer.iter()` use the same
[scoped array cursor](27-value-protocols.md#iteration-and-bindings). The
cursor holds the position. A fixed array still occupies exactly N item slots.
