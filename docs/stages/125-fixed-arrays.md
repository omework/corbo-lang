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
   occurrences. The shared aggregate operation validates each input and
   publishes the completed contents to one array owner. Ordinary scalar
   places are copied. Repeating a move of one non-scalar owner fails on
   its second use. A failed initialization follows the existing exit and
   cleanup flow for temporaries.
5. Ownership uses the shared sequence selection and restitution primitives.
   The receiver is frozen before index evaluation. A permanent move out
   of a cell is rejected. For `leaves data - [i]` the body proves the selection
   path and the call binds the known key to that exact array parent.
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

## One array resource

A parameter of type `[T; N]` starts with one ownership position. Its shape
has no indexed children. The shape table saves one element type and the
facts needed to propagate address and identity requirements through nested
arrays. Zero-length arrays still resolve the element layout and have no
element cleanup effect.

```corbo
fn update(bytes: [u8; 4096]) {
    {
        let first := bytes[0];
        let last := bytes[4095];
        first = 1;
        last = 2;
    }
    bytes[0] = 3;
}
```

During the inner scope two acquisitions mask two positions. A conflicting
use of the whole array fails. An unknown subscript must be disjoint from
each live acquisition on the same path. A fresh selection identity alone
proves nothing about disjointness. The two restitutions expose the original
array again. [Dynamic index facts](74-array-partial-availability.md#dynamic-index-facts)
allow simultaneous acquisitions under a proven inequality such as `i != j`.
Free projections can be pruned. The saved proof keeps each
evaluation and the guard under which it ran.

An item can itself hold an acquisition. For example, an array containing
a Handle must keep the original value masked. Composition preserves such
attachments, scope limits and read restrictions using the existing guarded
positions. Dynamic indexing distinguishes those outstanding attachments
and uses a single projection for the ordinary cells. An unused declaration
or absent enum payload creates no per-index ownership records.

Physical construction and cleanup still have work per initialized item.
At aggregate construction the planner reads the initializer bindings at
instruction entry and maps their addresses to the corresponding inline
destinations. It cannot infer placement from a later index operation.
The layout stage calculates the offsets from the element ABI. Validation
uses one element finalization contract and the backend applies it to the
physical inline cells in reverse order. A failed initializer never publishes
the array and only the completed temporaries require cleanup.

## Implementation boundaries

- Extents support integer constant expressions, named integer constants
  and primitive layout queries available during declaration typing. A count
  depending on a later nominal or specialized layout is diagnosed. The
  final layout pass can still answer `[T; N]::SIZE` and `[T; N]::ALIGN`.
- The 65,536 inline component budget is checked arithmetically from the
  element shape. Explicit repeated construction still has one evaluation
  per item. The flow and proof budgets still apply. Physical layout records
  one offset per inline cell.
- The new primitive selection is `array[i]`. Existing growing byte ranges
  keep their own descriptor semantics. No array-to-growing conversion or
  new range result type is introduced.

## Regression coverage and fixes

- The ownership integration tests compare saved resource counts for
  identical operations at lengths 4 and 4096. Primitive tests check failed
  overlap rollback, disjoint acquisitions and independent restitution.
- Package tests cover an absent optional 4096-byte payload and masking by
  stored handles. Native tests include a returned array of constructed
  structs with a dynamic acquisition and a subsequent literal read.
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

## Dispatcher profile

The original dispatcher snapshot declares an async method returning
`Result<Option<[u8; 4096]>, FileError>` with body `Ok(None)`. Both optimized
compilers reported the same outstanding restitution at `slot.state = state`.
A second fixture kept the imports, settings and that async method alone.
It completed all check stages on both versions.

| First check in watch mode | Before | One array resource |
| --- | ---: | ---: |
| Dispatcher ownership | 20,919.7 ms | 116.1 ms |
| Dispatcher through the same diagnostic | 21,569.2 ms | 735.4 ms |
| Isolated method ownership | 38,495.1 ms | 393.9 ms |
| Isolated method through successful check | 39,526.2 ms | 887.4 ms |

Measurements use the compiler's `CORBO_TIMINGS=1` spans for
`corboc check src/dispatcher.crb --watch` with the same std sources.
The baseline is one run and the revised column is the median of three
fresh processes. A failed check can stop earlier than a successful one.
Compare within each row. These timings exclude the watch interval.
Changing only the array length to 512, 1024 and 2048 gave 118.7, 114.0
and 111.3 ms of ownership work on the dispatcher snapshot. Resource-count
tests enforce the scaling property independently of machine speed.

## Iteration

`for slot in self.buffer` and `self.buffer.iter()` use the same
[scoped array cursor](27-value-protocols.md#iteration-and-bindings). The
cursor holds the position. A fixed array still occupies exactly N item slots.
