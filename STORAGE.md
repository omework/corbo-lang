# Corbo — Storage providers

**Status** — Implemented through native execution. See
[Stage 114](docs/stages/114-storage-providers.md) for the data flow, tests
and limits on items that require individual lifetime tracking.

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

- `storage<T>(data)` declares the provided type `T` and names the field whose
  backing region supplies the storage. The concrete receiver determines `T`,
  so callers write `points.new(x, y)` without repeating a type argument.
- A provider must define `system fn offset(self) usize`. It returns a **byte
  offset** measured from the start of the named field's backing region.
  Only the runtime may call it through compiler-generated construction.
  Explicit calls are forbidden even in `unchecked`.
- Only a storage provider may declare `alias push = new;`. The target must
  be the provider's instance construction operation. The alias takes no
  `pub` modifier, adds no wrapper call and grants no additional visibility.
  It does not rename the provider's own static constructor.
- For a struct, resolve the actual constructor of the specialized `T`.
  Each alias covers the full set of [`new` overloads](CONSTRUCTOR.md#111-repeated-new-declarations).
  For example, when `T` declares `new()` and `new(value: i64)`, the same
  `alias push = new;` accepts both `items.push()` and `items.push(42)`.
  Both spellings check the same visibility, argument count, argument types,
  qualifications, generic constraints and ownership relationships as ordinary
  construction of `T`. The usual initialization checks, including CORE-07,
  apply on every successful exit.

For example, given only `Point::new(x: i64, y: i64)`, `points.push(3, 4)`
is valid and `points.push(3)` is an arity error. Passing an existing Point
does not implicitly move it into a new slot. The constructor would have to
accept that argument under its own contract.

## Execution order

1. Acquire the provider exclusively for the construction operation. Preserve
   ordinary argument evaluation order and check conflicting acquisitions.
2. The runtime calls `offset()` once and derives the destination by adding
   the returned byte count to the backing region's base address. It uses
   checked arithmetic and verifies that the entire destination is vacant,
   aligned to `T::ALIGN` and inside the authorized bounds. For a growing
   sequence, the destination must start at the initialized prefix's end
   and the provider must have growth authority.
3. Use that destination as the constructor's implicit `self`, or initialize
   a scalar there by copying its value. No code may read an uninitialized
   item as a completed `T`.
4. On successful completion the provider owns one more initialized item.
   For a sequence, publish the extended bounds and increment the count
   before ending the provider acquisition. Subsequent access and eventual
   cleanup follow the existing rules for initialized contents.

Only one provider callback is required. The provider computes a number.
The system alone handles addresses and keeps the vacant destination private
until initialization completes. The current constructor model has no
recoverable failure exit. Capacity exhaustion remains fatal. No rollback
protocol for fallible constructors is specified.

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

## Vector implementation

The installed [std::Vector](stdlib/src/collections.crb) is a provider.
Vector computes the byte offset from the initialized count. It needs no
separate cursor, address manipulation or `unchecked` block.

```corbo
#(type:T)
pub struct Vector: storage<T>(data) {
    data: [T];

    pub new() {}

    alias push = new;

    system fn offset(self) usize {
        let count = self.data.len();

        if T::SIZE == 0 {
            return count;
        }

        return count * T::SIZE;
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

For three initialized `i64` elements, `offset()` returns `3 * 8 = 24` bytes.
With a backing base of `0x1000`, the system constructs the fourth element
at `0x1018`. The system adds the offset exactly once.

The backing region starts aligned to `T::ALIGN`. The checked multiplication
uses `T::SIZE`, which already includes alignment padding. For zero-sized
types, the [existing one-byte identity charge](MEMORY_ALLOCATION.md#unsized-sequence-fields-implicit-growing-storage)
makes the byte offset equal to the count. No element carries an extra
address word. A narrowed range cannot recover growth authority.

## Repeated construction

The initialized prefix belongs to the provider. Its length lives in the
sequence descriptor. Self-contained elements need no individual owner
records between insertions. Indexing still creates a checked acquisition
of the selected element. A live conflicting acquisition prevents another
insertion. Cleanup visits the actual initialized items in reverse order.

An item may contain a separately reserved scalar buffer. Each prepared
slot receives its own bounded child region. The parent records that child's
reservation and byte offset. Removing the item finalizes it before releasing
the child and retiring the slot metadata. This permits repeated construction
without sharing one backing reservation among live items. Scoped receipts
and other outstanding external identities still require individual evidence.
See [Stage 115](docs/stages/115-stdlib-completion.md) for the review decisions.
The existing raw sequence operation `[T].push(value)` retains its own
contract. The [raw sequence reproducer](docs/reproducers/std-freeze/clients/repeat.crb)
and the [Vector loop](stdlib/tests/vector.crb) exercise different operations.

## Acceptance checks

- Verify both call spellings through the normal pipeline, including rejection
  of inaccessible constructors, wrong arguments and direct system calls.
- Reject aliases on ordinary types, aliases of other operations and aliases
  with independent visibility.
- Verify that three `i64` items give a 24-byte offset. Check padding,
  zero-sized elements, arithmetic overflow, misalignment, occupied positions
  and selection of the declared field when several regions exist.
- Construct a composite in its final storage, access it through `index`,
  restore the acquisition and verify one cleanup for each initialized item.
- Append a scalar literal and the same variable twice. Verify independent
  contents, the source's availability and the original `:=` obligation.
- Run a loop that appends three bytes, verify length and contents, then
  check capacity exhaustion and forbidden growth through narrowed bounds.
