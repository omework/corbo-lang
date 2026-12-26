# Corbo — Storage providers

**Status** — The provider contract below is agreed. The Vector sketch is a
proposal for review. The compiler does not yet support this protocol.

## Construction and ownership

A storage provider selects the destination of a new value. The provided
type defines how to initialize that value. The provider definitively owns
the completed item.

| Expression | Destination and owner |
| --- | --- |
| `let point = Point::new(x, y)` | Ordinary construction with implicit placement and a local owner |
| `let points = Vector<Point>::new()` | Ordinary construction of the vector itself |
| `points.new(x, y)` | A destination supplied and owned by `points` |
| `points.push(x, y)` | The same operation through the vector's alias |

The last two forms construct one Point directly at its final address.
There is no intermediate Point to move, copy or restitute. The caller
does not acquire a second owner or receive a raw address. Existing
construction and transfer rules still apply to the constructor arguments.

## Provider contract

- `storage<T>` declares the provided type. The concrete receiver determines
  `T`, so callers write `points.new(x, y)` without repeating a type argument.
- A provider must define `system fn allocate(self) Address<T>`. The author
  implements the allocation policy. Only the runtime, through compiler-generated
  construction, may invoke the method. Explicit calls are forbidden even in
  `unchecked`.
- Only a storage provider may declare `alias push = new;`. The target must
  be the provider's instance construction operation. The alias takes no
  `pub` modifier, adds no wrapper call and grants no additional visibility.
  It does not rename the provider's own static constructor.
- For a struct, resolve the actual constructor of the specialized `T`.
  Both spellings check the same visibility, argument count, argument types,
  qualifications, generic constraints and ownership relationships as ordinary
  construction of `T`. The usual initialization checks, including CORE-07,
  apply on every successful exit.

For example, given `Point::new(x: i64, y: i64)`, `points.push(3, 4)`
is valid and `points.push(3)` is an arity error. Passing an existing Point
does not implicitly move it into a new slot. The constructor would have to
accept that argument under its own contract.

## Execution order

1. Acquire the provider exclusively for the construction operation. Preserve
   ordinary argument evaluation order and check conflicting acquisitions.
2. The runtime requests a destination through `allocate()`. The provider
   selects and reserves a vacant position. It may advance its allocation
   cursor at this step. The destination must be aligned, bounded and large
   enough for `T` within the provider's authorized storage.
3. Use that destination as the constructor's implicit `self`, or initialize
   a scalar there by copying its value. No code may read an uninitialized
   item as a completed `T`.
4. On successful completion the provider owns one more initialized item.
   End the provider acquisition. Subsequent access and eventual cleanup
   follow the existing rules for initialized contents.

Only one provider callback is required. Reserving a position does not itself
prove initialization. A provider may manage its cursor during allocation
while the shared construction machinery enforces completion. The current
constructor model has no recoverable failure exit. Capacity exhaustion
remains fatal. No rollback protocol for fallible constructors is specified.

## Scalar initialization

For a primitive integer, float, bool or char, the provider accepts one
compatible literal or readable scalar variable. Initialize an independent
item using the same scalar copy as `=`. A temporary source keeps its own
restitution obligation. A masked source remains inaccessible.

```corbo
let numbers = Vector<i64>::new();
let n = 10;

numbers.push(42);
numbers.new(n);
numbers.push(n);
n += 1;
// numbers contains 42, 10, 10. The caller still owns n, now 11.
```

This rule is specific to initializing a destination. Ordinary calls,
returns, `retain` and explicit `:=` keep their existing semantics.
Enums do not qualify for implicit scalar copying. Variant construction
through a provider remains open.

## Proposed Vector implementation

This sketch adapts [the existing collection](stdlib/src/collections.crb).
**`reserve_next()` is a proposed operation on `[T]`.** Its spelling and
implementation have not been approved. The other methods keep the current
query and partial acquisition contracts.

```corbo
#(type:T)
pub struct Vector: storage<T> {
    data: [T];

    pub new() {}

    alias push = new;

    system fn allocate(self) Address<T> {
        unchecked {
            return self.data.reserve_next();
        }
    }

    pub fn len(self: read) usize {
        return self.data.len();
    }

    pub fn capacity(self: read) usize {
        return self.data.capacity();
    }

    pub fn is_empty(self: read) bool {
        return self.data.len() == 0;
    }

    pub fn index(self, i: read usize) T
    #(return: partial self.data in scope(i: unique)) {
        return self.data[i];
    }
}
```

The vector's policy is to append at the initialized end of its existing
region. A shared sequence operation would check growth authority, capacity,
stride, alignment and bounds before supplying the destination. A narrowed
range cannot recover growth authority. The compiler must not select behavior
by the name `Vector`.

## Open implementation questions

**Uninitialized destinations.** `addrof(self.data[self.data.len()])`
would index outside the initialized prefix. An ordinary [Address<T>](HANDLE.md)
acquires an existing value and owes restitution. The allocation result
instead designates vacant storage for a single construction. The compiler
needs to enforce that distinction, including preventing premature `valueof`
and escape of the destination. The representation remains open.

**Sequence layout.** The current [sequence layout](docs/stages/75-sequence-execution.md)
reserves the aligned space for one `T` at each position. The next destination
starts at the checked end of the initialized prefix. The stride is `T::SIZE`
including padding, with one byte charged for an empty position. There is no
per-item address word. Existing composite acquisitions can still designate
another stable reservation through the runtime binding table. Construction at
the destination and publication after success remain separate operations.
The proposed storage provider syntax is still pending.

**Repeated construction.** The current validator records a new child for
each insertion into a persistent sequence. A loop needs a finite account
of initialized contents that preserves outstanding partial acquisitions,
restitution and exactly-once cleanup. Changing the call syntax alone does
not resolve [the existing loop failure](docs/reproducers/std-freeze/clients/repeat.crb).

## Acceptance checks for implementation

- Verify both call spellings through the normal pipeline, including rejection
  of inaccessible constructors, wrong arguments and direct system calls.
- Reject aliases on ordinary types, aliases of other operations and aliases
  with independent visibility.
- Construct a composite in its final storage, access it through `index`,
  restore the acquisition and verify one cleanup for each initialized item.
- Append a scalar literal and the same variable twice. Verify independent
  contents, the source's availability and the original `:=` obligation.
- Run a loop that appends three bytes, verify length and contents, then
  check capacity exhaustion and forbidden growth through narrowed bounds.
