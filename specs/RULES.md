# How Corbo works

[Try the language](../README.md) · [Detailed specifications](README.md) · [Compiler coverage](../compiler/README.md#compiler-pipeline-checklist)

Corbo is an experimental systems language. Its starting question is **who can
use this value right now, and who gets it next?** A caller can hand a value
to a function, let the function change it, and get it back without writing
a return statement for that value. Corbo calls that last step **restitution**.

This guide combines the current rules and their amendments. Read each
program using Corbo's contracts. The `rust` tag on code fences supplies
GitHub syntax highlighting only. Save the examples as `.crb` files and use
[`corboc`](../README.md#build-and-run) to check them.

[Seven rules](#the-seven-rules) · [Assignments](#assignment-and-calls) ·
[Signatures](#reading-a-signature) · [Parts](#working-with-part-of-a-value) ·
[Scope](#scope-and-indirection) · [Markers](#markers-on-declarations) ·
[Memory](#where-the-bytes-live) · [Cleanup](#how-a-value-ends) · [Async](#when-execution-is-deferred) ·
[Generics](#other-declarations-you-will-encounter) · [Limits](#what-the-compiler-can-promise)

<!-- corbo handoff exit=42 -->
```rust
fn add_one(n: i64) {
    n += 1;
}

fn main() i64 {
    let count = 40;
    let snapshot = count;

    {
        let current := count;
        add_one(current);
        current += 1;
    }

    if snapshot != 40 {
        return 1;
    }
    return count;
}
```

`snapshot` still contains 40. `count` contains 42. The first increment
happened inside a function that returns no value. The complete programs
in this guide use `fn main() i64` to expose a result as the exit status
or `fn main()` when no return value is needed. Here is the entire
ownership history of the integer that began in `count`.

| Point in the program | Who can use that integer? | Who is waiting? | Value |
| --- | --- | --- | --- |
| After `let snapshot = count` | `count` | Nobody. `snapshot` owns a separate integer. | 40 |
| After `let current := count` | `current` | `count` | 40 |
| Inside `add_one` after the increment | `n` | `current`, then `count` | 41 |
| On return from `add_one` | `current` | `count` | 41 |
| After `current += 1` | `current` | `count` | 42 |
| After the inner block | `count` | Nobody | 42 |

A **label** is a name or position such as `count`, `packet.header` or
`items[2]`. A label waiting for restitution is **masked**. Reading it,
writing it or destroying its value would conflict with the current owner.
The arrows `count → current → n` describe the order in which control
changed hands. The live integer can stay at one address throughout.

This is **Zero Ref**. Checked Corbo programs express access through
ownership of values and parts of values. There is no source reference
type, lifetime parameter or implicit permission to create several readers.
A compiler can use machine addresses to implement those transfers.
The compiler checks whether each acquisition can be honored.

**Design goals.** Corbo aims to make memory use predictable, provide memory
safety in checked code, keep live addresses stable and leave as little
ownership bookkeeping as possible for the running program. Its safety
and performance goals require evidence. They are not promises that every
program is safe or faster than one written in another language.

If you know another systems language, three details are easy to miss here.
A plain parameter can change the caller's integer. A `read` parameter still
has exclusive access. A result can keep an input acquired after the call
ends. None of those conclusions follows from the type name alone.

## The seven rules

These identifiers follow the [revised rules](RULES_REVISION.md). The
[assignment amendment](ASSIGNMENT_OPERATORS_REVISION.md) determines what
`=` and `:=` do. The examples below use current syntax.

| Rule | Guarantee | Consequence |
| --- | --- | --- |
| **CORE-01 · Exclusive ownership** | Each live value has one active owner. Independent acquisitions must be disjoint. | Even a `read` acquisition masks the previous label for that part. |
| **CORE-02 · Transfer** | An ordinary acquisition is temporary unless the operation specifies a definitive transfer. | An ordinary call can modify its argument. A chain of temporary transfers makes only the last owner active. |
| **CORE-03 · Restitution** | A temporary owner must give its predecessor a valid value of the expected type before the destination dies. | Changes survive the call. A returned acquisition can postpone restitution. |
| **CORE-04 · Retention** | `retain` means **no restitution** to the source of that transfer. The receiver takes responsibility for the value. | The receiver can destroy it or transfer it onward. An existing obligation cannot simply be erased. |
| **CORE-05 · Integrity** | An operation that needs a whole value, including destruction, requires all its parts to be valid and available. | While a field is out, a disjoint sibling can remain usable. The containing object cannot be consumed as a whole. |
| **CORE-06 · Destruction** | A definitive owner destroys what it still owns when its lifetime ends. A temporary owner restitutes what it acquired. | There is one cleanup responsibility per owned value, even across early returns. |
| **CORE-07 · Struct fields** | A struct must definitively own its fields at initialization, replacement and restitution. | A field may be temporarily acquired **from** the struct. A temporary value owing restitution outside the struct cannot be installed **in** that field. |

The distinction in CORE-07 matters for containers. If a reader owns a
`Handle<File>`, the reader owns the handle definitively. The handle manages
a separate, temporary acquisition of the file. The file stays in its own
storage. See [scope and indirection](#scope-and-indirection).

## Assignment and calls

Read the **operation** before the type. The same integer can be copied by
assignment and then acquired temporarily by a call, as in `add_one`.

| Operation | Effect on an available source |
| --- | --- |
| `let b = a;` for an integer, float, `bool` or `char` | Copy the scalar into independent storage. Both labels remain usable. |
| `let b = a;` for a definitively owned struct, enum or other non-copy value | Transfer ownership definitively. Ending `b` does not restore `a`. |
| `let b := a;` | Acquire temporarily, including for scalars. Restore `a` when the acquisition ends. |
| `update(a)` with `fn update(x: T)` | Temporarily acquire `a`. Restitute on completion unless the result carries the acquisition. |
| `consume(a)` with `fn consume(x: retain T)` | Transfer definitively. The signature tells the caller to give up `a`. |
| `let b = make();` | A non-copy result carries its existing obligations into the new binding. Scalar assignment can copy the completed value and release the acquisition. |

`:=` needs a real place to give the value back to and an accessible,
uninitialized destination. `let x := 42;` has no such origin. Initialize a
local with `=` first. A temporary assignment cannot overwrite an existing
value. Ordinary replacement must settle the old value and preserve the
destination's own obligations.

Passing or returning a scalar does **not** by itself copy it. To produce
an independent scalar, assign it to a new local and return that local.
An enum with no payload is still an enum. Duplication of a non-scalar
requires an operation supplied by its type, such as `clone()`. Inspect its
contract to see what the clone shares.

Two values of the same concrete enum type support `==` and `!=` if every
variant is payload-free. Comparing them reads their tags and leaves both
values with their owners. Use `match` to inspect an enum with payloads.

```corbo
enum State { Free, Busy }
struct Slot { state: State; new() { self.state = State::Free; } }

fn claim(slot: Slot) {
    if slot.state == State::Free {
        slot.state = State::Busy;
    }
}
```

`State::Busy` constructs a new value in the field. Assigning a named
enum instead still requires definitive ownership of that value.

**Rejected · E0402.** Moving the read below the closing brace restores
access. Changing the first assignment to `let current = count;` would
change the meaning instead. The increment would affect a separate integer.

<!-- corbo masked error=E0402 -->
```rust
fn main() {
    let count = 40;
    {
        let current := count;
        current += 2;
        let too_early = count;
    }
}
```

### When ownership changes for good

<!-- corbo consumed error=E0401 -->
```rust
struct Ticket {
    id: i64;

    new(id: read i64) {
        self.id = id;
    }
}

fn redeem(ticket: retain Ticket) {}

fn main() {
    let first = Ticket::new(42);
    let second = first;
    redeem(second);
    let too_late = second.id;
}
```

**Rejected · E0401.** `first` gave up the ticket at assignment. Then
`second` gave it up at the call. Even an empty `redeem` body takes
responsibility for destruction because the signature says `retain`.
Remove `retain` if the operation should give the ticket back. That
would restore `second` alone. The transfer from `first` was definitive.

## Reading a signature

Read a callable in four steps. What comes in? What may the result carry?
Where may it live? Does the call end the receiver's life?

<!-- corbo choice exit=42 -->
```rust
fn choose(flag: read bool, a: i64, b: i64) i64
    from a | b {
    if flag {
        return a;
    }
    return b;
}

fn main() i64 {
    let left = 20;
    let right = 21;
    {
        let selected := choose(false, left, right);
        selected += 1;
    }
    return left + right;
}
```

`from a | b` permits either input. It says nothing about which value of
`flag` selects which source. Even with `false` at the call site, a caller
must leave both candidates available to the result while it lives.
This body selects `right`. Only `right` changes. After restitution the
caller can use both, giving `20 + 22`.

### Input contracts

Write optional parameter qualifiers after the colon in the order
`value: retain read send T`. Each answers a separate question.

| Form | Question it answers |
| --- | --- |
| `value: T` | Who can use it during the call? The callee temporarily owns it and can modify it if its other restrictions permit. |
| `value: retain T` | Who takes final responsibility? The callee. |
| `value: read T` | Can this access modify the value? No. The restriction follows components and nested calls. |
| `value: send T` | Can this value cross threads? Its stored contents must qualify. This requirement alone launches nothing. |
| `value: Batch{values}` | How much does the callee need? Only the selected part. A partial input cannot be retained. |

Receivers use `self` or forms such as `self: read`. A closure can use
`|value: read send|` when the type is inferred. A block can state its
own contract with `with(read data) { ... }` or
`with(retain item, read settings) { ... }`. A block's temporary
acquisitions end with the block unless an obligation continues through
an allowed result.

### Result relationships

The return type describes **what** the caller gets. Result clauses describe
**which inputs** can still be involved. They follow the result type, before
the body. A constructor has an implicit result, so its clauses follow the
parameters. Separate distinct clauses with commas.

| Clause | What the caller must allow for |
| --- | --- |
| No relationship on a named callable | An independent result. A computed value can depend on input data without keeping input storage. |
| `from value` or `from self.field` | The result may be that input or carry its ownership relationship. |
| `from a \| b` | Either source is possible. |
| `from (a, b)` | A path carrying these inputs must carry both together. |
| `leaves self - .data[i]` | The result can temporarily take one selected element. |
| `leaves self - (.reader, .writer)` | The result can take both disjoint parts together, as in [TCP split](../stdlib/src/net/tcp/socket.crb). |
| `inherits self` | A distinct result carries the receiver's existing constraints. The receiver itself remains usable after the call. |

A `from` clause permits a source. It does not force the function to return
that source on every path. An independent result is allowed. The compiler
checks the body against its declaration. The signature neither allocates a
result buffer nor instructs the program to copy a payload.

Consider two descriptors, `a` and `b`, where `b` was produced by a method
declaring `inherits self` on `a`. If `a` already kept another value masked,
ending `a` alone cannot restore that value while `b` still depends on it.
There is one outstanding acquisition, with two holders of its constraints.
Access still requires the appropriate operation. See
[constraint inheritance](../docs/stages/127-inherits.md) and
[callable contracts](RETURN_CONTRACTS.md).

## Working with part of a value

When a function only needs the header of a packet, it can declare
`packet: Packet{header}`. The caller passes `packet`. The callee sees
only the selected fields. By contrast, a result clause such as
`leaves self - .values[i]` says which part may still be out **after**
a call. The subtraction describes availability. It never removes an
element or changes a collection's length.

<!-- corbo elements exit=42 -->
```rust
struct Pair {
    values: [i64; 2];

    new() {
        self.values = [20, 20];
    }

    fn index(self, i: read usize) i64
        leaves self - .values[i] {
        return self.values[i];
    }
}

fn main() i64 {
    let pair = Pair::new();
    {
        let left := pair[0];
        let right := pair[1];
        left += 1;
        right += 1;
    }
    return pair[0] + pair[1];
}
```

`pair[0]` calls `pair.index(0)`. While `left` is active, element 1 is
still available. After both acquisitions end, `pair` is whole again.
The two elements stayed in their original slots.

**Rejected · E0406.** Both labels would control element 0 at the same time.

<!-- corbo overlap error=E0406 -->
```rust
fn main() {
    let values: [i64; 2] = [20, 22];
    let first := values[0];
    let second := values[0];
}
```

For simultaneous selections `data[i]` and `data[j]` the compiler needs
proof that the positions differ. Distinct variable names alone prove
nothing. A contract selecting `[i % 2]` must account for the fact that
0 and 2 select the same slot. A temporary transfer from an item must
eventually restore that position. Use a collection operation such as
`drop_last()` to destroy an element in place.

### Inspecting and decomposing an enum

Use `is` and `is not` to test the active variant. The result is a Boolean.
A test without parentheses reads only the discriminant, even for a variant
with a payload. Qualify variants with their enum type, as in
`command is Command::Add`. Only the standard `Option` and `Result` variants
allow the short names `Some`, `None`, `Ok` and `Err`. This applies at every
level of a nested pattern.

`if` and `while` also accept positive decomposition. Match every discriminant
before temporarily acquiring any named payload. Parentheses require the
declared payload count. A wildcard `_` leaves its payload untouched.
A semicolon separates the pattern from an optional Boolean guard.

```corbo
if result is Some(Ok(value)); value > 10 {
    print(value);
}
```

The guard can only read the extracted values. Success opens the body with
ordinary temporary access subject to the source's restrictions. A failed
guard restores the acquisitions before the alternative runs. Every exit from
the body restores them as well. A loop evaluates its source once per test.
`if let` and `while let` retain their existing initialization rules.

Only a standalone positive pattern condition can bind names. Use the guard
for additional logic. Boolean composition, negated tests, `guarantee` and
postfix conditions cannot introduce bindings.

```corbo
return if result is None;
continue if state is State::Idle;
break if finished;
counter += 1 if enabled;
process(value) if ready;
```

A postfix condition executes before the instruction, including its arguments
or return expression. It cannot conditionally declare a binding. Enum tests
refine the possible active variants on each successor. Writes that can change
the discriminant invalidate that evidence.

### Establishing a fact with `guarantee`

Use `guarantee(condition);` when continuing would be a programming error
if the condition were false. The condition must have type `bool`. Corbo
evaluates it once each time execution reaches the instruction, with the
usual left-to-right short circuit for `&&` and `||`.

<!-- corbo guarantee exit=42 -->
```rust
fn update(buffer: [i64; 2], i: usize, j: usize) {
    guarantee(i != j);

    let a := buffer[i];
    let b := buffer[j];
    a = 40;
    b = 2;
}

fn main() i64 {
    let v = [0, 0];
    update(v, 0, 1);
    return v[0] + v[1];
}
```

Only the true path continues, so the two acquisitions can coexist. Calling
`update(v, 1, 1)` stops the program at the guarantee before either access.
Both indices still have to be in bounds. A later write to `i` or `j`
invalidates the comparison for the changed value.

- If the compiler proves the condition false, compilation fails. Examples
  include `guarantee(2 + 2 == 5);` and `guarantee(i != i);` for an integer `i`.
- Otherwise, a false result at runtime is fatal, including in release builds.
  Use an ordinary `if` when the caller can recover from invalid input.

The compiler uses the [facts it can establish](../docs/stages/34-ownership-flow.md#guarantee).
An expression like `flag || i != j` can succeed with equal indices, so
it cannot justify both acquisitions.

### Bounds belong to the acquisition

For a user type, `data[x..y]` calls `data.range(x, y)`. The method
implements the selection. Built-in sequence ranges use a start-inclusive,
end-exclusive interval. An empty interval masks no bytes. A derived
acquisition can narrow its parent's bounds and can never widen them.

[`String.range`](../stdlib/src/string.crb) checks UTF-8 boundaries and
uses `narrow(self, self.buffer.bytes[start..end])` to return another
`String` over the same backing storage. Each new range uses offsets
relative to its current bounds.

```text
Original bytes       a   b   c   d   e   f
Boundary           0   1   2   3   4   5   6
text[1..5]             | b   c   d   e |       "bcde"
part[1..3]                 | c   d |           "cd"
```

For `"éX"`, `[0..2]` selects the complete first character. `[0..1]`
cuts its encoding and stops the program. Use `slice` for a recoverable
boundary error and a byte sequence. The library supplies the text policy.
The compiler enforces the underlying [bounded acquisition](PARTIAL_RESOURCES.md).

## Scope and indirection

**How far may a value travel?** The `scope` qualifier sets a limit. A type
marker limits every instance. A result qualifier limits the particular
result of that call. Neither grants access to another value. That relationship is
expressed separately.

<!-- corbo scoped exit=42 -->
```rust
use std::Handle;

fn wrap(value: i64) scope Handle<i64>
    from value {
    return Handle::new(value);
}

fn main() i64 {
    let count = 40;
    {
        let handle = wrap(count);
        let current := *handle;
        current += 2;
    }
    return count;
}
```

1. `from value` keeps `count` acquired by the returned handle.
2. `scope` ties the fresh result to the block that first receives it for
   use. A scoped method result must also end before its receiver dies.
3. `*handle` invokes `deref`. The acquired target returns to the handle
   when `current` ends. Ending the handle restores `count`.
4. Moving the handle into a holder passes its limits to that holder.
   Every applicable limit remains in force, even after `retain`.

A scoped factory can forward a fresh result directly to its caller.
Binding it to a local first fixes the limit there. Returning that local
cannot extend the limit or make a handle to dead local storage valid.
The same reasoning applies across suspension.
[Fresh nested construction](../docs/design/caller-scoped-construction.md)
is an approved rule still under review.

A constructor may initialize a [fresh scoped field](HANDLE.md#direct-construction-into-a-field)
directly in the receiving object's scope. When a field acquires an
initialized sibling, the enclosing object owns both. Access to the
acquired field must go through its holder until restitution. Moving the
complete object preserves the mask. For example, a table can protect its
[dispatcher with a mutex state](STORAGE.md#protecting-a-sibling-field).

### Markers on declarations

| Declaration | Effect |
| --- | --- |
| `struct Config: read` | After construction, mutation through the value and its components is restricted transitively. |
| `struct Ticket: scope` | Each instance must finish within its receiving scope. |
| `struct Local: !send` | Instances cannot cross a thread boundary. |
| `struct Handle: scope !send` | Both restrictions apply independently. |
| `struct Vector: storage<T>(data)` | The provider selects `data` as the destination for in-place construction of `T`. |

Structs and enums can combine optional `read scope !send` markers in
that order. The storage provider form is a separate struct declaration
form. Values qualify as send by default. A stored non-send field, enum
payload or capture propagates that restriction through its holders.
An unused generic argument alone has no such effect.

### Reading a real library contract

Take the signature of [`Pool.get`](../stdlib/src/collections/pool.crb).

```text
pub fn get(self, i: read usize) scope A<T>
    leaves self - .slots[i]
```

- `self` gives the method temporary access to the pool. `i: read usize`
  lets it inspect the index.
- `scope A<T>` gives the caller an owned descriptor with a limited lifetime.
  The declaration of `A<T>` also marks it `!send`.
- `leaves self - .slots[i]` identifies the exact slot that remains
  unavailable. A demonstrably disjoint slot can still be acquired.
- The method has no `drops` property. The pool survives. When the descriptor
  ends, the slot becomes available with its current contents. The pool
  destroys the item when it clears the slot or is itself destroyed.

Each part of the signature answers a different question. Knowing only that
`get` returns `A<T>` would leave the caller unable to identify the slot.

## Where the bytes live

The compiler resolves a label to storage, a type, a size and the bounds
currently available through that label. **Ownership decides who can use
the bytes. Placement decides where the bytes live.** A transfer can
change the answer to the first question without changing the second.

The **datastack** reserves a range of virtual addresses. Reserving room
for a value advances an aligned cursor. Pages become available on demand
as the program touches them. A reservation, an initialized value and a
committed memory page are three different things.

```text
Lower addresses                                      Higher addresses
| parent locals | result reservation | child locals | unused capacity |
                                     ^              ^
                               child entry       cursor
```

This is one possible plan for a call producing a fresh result. The
caller can reserve the destination before entering the child. If two
candidate results must coexist, their storage must be distinct. The
chosen value can survive at its existing address. The other is cleaned
when its owner ends. The stack cursor can rewind only past a suffix
whose storage is no longer needed. **Cleanup can happen before storage
reclamation.** An interior hole does not become an ordinary allocation
site.

### Fixed layout and growth

| Type | Fixed part | What can change? |
| --- | --- | --- |
| `[T; N]` | Exactly `N` inline elements | Values can change. Length and capacity are `N`. |
| `[T]` | A descriptor for a separate, bounded region | Initialized length can grow within the creation-time capacity. |
| Struct containing two `[T]` fields | Both descriptors and the other inline fields | Each growing field has its own exclusive region. |

`[Item::new(); 3]` constructs three independent items. A fixed array has
no vacant fourth slot. For growing storage the initialized prefix is
usable. Spare capacity is reserved for construction. A forbidden tail
protects the end of the region. Exhaustion is fatal. The program cannot
silently relocate existing items to a larger allocation.

`T::SIZE` and `T::ALIGN` are compiler-computed constants for concrete
types. Size includes the layout padding needed for consecutive items.
Alignment is the required address multiple. A zero-sized item still needs a distinct position in a growing sequence.
The provider charges one byte per such position. A growing field's descriptor
contributes to the enclosing type's size. Its backing capacity and
forbidden tail are accounted for separately. Recursive inline layouts
with no finite size are rejected.

A program using only fixed layouts needs no region annotation. The current
compiler requires a capacity for growing storage (E0604). Use
`#(datastack: region_size = 1K)` to set a default **per growing region**.
Use `#(stack_region: max_size = 1K)` on a block to change the budget for
new regions there. Neither form initializes elements or resizes existing
regions. See [memory allocation](MEMORY_ALLOCATION.md).

### Constructing directly in a container

<!-- corbo in-place exit=42 -->
```rust
use std::Vector;

struct Point {
    x: i64;
    y: i64;

    new(x: read i64, y: read i64) {
        self.x = x;
        self.y = y;
    }
}

#(datastack: region_size = 1K)
fn main() i64 {
    let points = Vector<Point>::new();
    points.push(20, 22);
    let point := points[0];
    return point.x + point.y;
}
```

[Vector](../stdlib/src/collections.crb) declares `storage<T>(data)`
and `alias push = new;`. The system calls its private
`system fn offset(self) usize` to get a **byte offset**. It checks the
destination against the initialized prefix, alignment and capacity,
then constructs `Point` directly there. The item becomes available after
initialization. The vector owns it. A scalar initializer copies the
scalar into that destination.

With two `i64` fields, each `Point` uses 16 bytes. The 1 KiB region can
hold 64 of them. The program initializes just one.

The provider chooses **where**. The item's `new` chooses **how**. A type
can overload `new` by argument count and types. Names or ownership
qualifiers alone cannot distinguish the same argument types. Every
successful constructor exit must initialize every field. `self` names
the destination during construction, even for a `read` type. A fallible
factory can instead return a declared `Result<T, E>`. See
[constructors](../docs/stages/126-constructor-overloads.md) and
[provider limits](../docs/stages/114-storage-providers.md#limits).

## How a value ends

At a block exit, follow the values that are leaving. A `return` can
transfer a local owned value to the caller. A result carrying an outside
acquisition keeps its restitution destination. An intermediate local
that disappears cannot remain that destination. Everything else still
owned by the block must be settled, including on early exits.

| Method property | Effect |
| --- | --- |
| `fn finish(self) i64: drops` | Calling it consumes the complete, definitively owned receiver. The caller can keep the result and cannot use the receiver again. |
| `fn flush(self): required` | The method must run before destruction. Calling it alone leaves the receiver alive. |
| `fn join(self) T: drops required` | An explicit call completes the obligation and consumes the receiver. An outstanding no-argument call runs during cleanup. |

These are signature fragments. Method properties follow a colon **after**
any result clauses. Properties are space separated. A type may have
multiple consuming methods and at most one required method. Only
synchronous std and compiler-provided methods can currently be `required`.
A required method that needs arguments must be called explicitly on every
path that would destroy the value. The compiler cannot supply those arguments. A completed obligation stays
satisfied across mutations and ownership transfers of that value. A newly
constructed value in the same slot begins its own lifetime.

For each exit, the compiler respects restitution dependencies and otherwise
cleans up locals in reverse declaration order. During destruction it
completes outstanding required work, finalizes any unused implicit result,
calls `clean(self)` if present, then finalizes the contents. A different
consuming method cannot bypass required work. A normal restitution does
not call `clean` on the value being restored. See
[method lifecycle](../docs/stages/129-method-lifecycle.md).

### Failure paths follow the same rules

Use `Option<T>` for absence and `Result<T, E>` for a recoverable failure.
Import the types from std. `Some`, `None`, `Ok` and `Err` are available
by default unless shadowed. `()` is the value and type for an empty success.
A function with no returned value can simply declare `fn main() {}`.

In a two-variant enum, `#(?)` marks the arm that triggers propagation.
`?` extracts the other arm or takes the declared propagation path.
`?.return(1)` exits with the chosen status on the marked arm. A different
error type needs explicit handling. `if let` and `while let` bind the
unmarked payload. Choose `=` to accept a fresh value or a result that
already carries a restitution obligation. Use `:=` to require a temporary
acquisition with a proven origin. When an iterator supplies an acquired
item, both forms can update that same item. A scalar copy needs `=`.

```corbo
let cursor = slots.iter();
while let slot := cursor.next() {
    slot.bump();
}
```

Each iteration restores its acquired item before the next call.
[Conditional initialization](ASSIGNMENT_OPERATORS_REVISION.md#31-conditional-initialization)
also explains the failure path.

A value loop evaluates its source once. If it provides
`iter()`, the loop calls that factory once and advances its result with
`next()`. Otherwise the source itself must provide `next()`. The same
two-arm convention distinguishes each item from exhaustion. A named iterator
keeps its position after `break`.

Both `[T]` and `[T; N]` provide `iter()`. The returned scoped cursor owns
the position. Each new traversal starts at zero and stops at the current
initialized length. [Array iteration](../docs/stages/27-value-protocols.md#iteration-and-bindings)
explains acquisition and restitution.
See [value protocols](../docs/stages/27-value-protocols.md). All exits still owe cleanup and
restitution. [Error handling](ERROR_HANDLING.md) records why the compiler
does not automatically widen the declared error type.

## When execution is deferred

The following example brings together partial acquisition, growing
storage, suspension and the boundary between a Future and a launched job.

<!-- corbo pending exit=42 -->
```rust
use std::Vector;
use std::babi;

#(datastack: region_size = 1K)
struct Batch {
    values: Vector<i64>;
    bias: i64;

    new() {
        self.values = Vector<i64>::new();
        self.bias = 0;
    }
}

async fn fill(batch: Batch{values}) {
    yield;
    batch.values.push(40);
}

async fn process() i64 {
    let batch = Batch::new();
    let pending = fill(batch);

    batch.bias = 2;
    pending.await;

    return batch.values[0] + batch.bias;
}

fn main() i64 {
    let task = babi::spawn(process());
    return task.join();
}
```

| Instruction | What changes? |
| --- | --- |
| `let pending = fill(batch);` | The new Future acquires `batch.values` immediately. The body of `fill` has yet to run. |
| `batch.bias = 2;` | The caller still owns this disjoint field. Reading the entire batch here would fail. |
| `pending.await;` | Execution drives `fill`. Its `yield` preserves the acquisition. Completion returns no payload, so `values` is restored. |
| `return batch.values[0] + batch.bias;` | Both parts are usable. The calculation produces an independent integer. |
| `task.join()` in `main` | The synchronous caller collects 42 from the launched task. |

### Which wait is legal?

| Expression | Result | How to collect it |
| --- | --- | --- |
| `fill(batch)` | Lazy Future | `.await` inside an async body |
| `babi::spawn(process())` | Scheduled task handle | `.join()` from synchronous code, or `.await` in an async body |
| `babi::spawn_blocking({ ... })` | Completion Future for offloaded work | `.await` inside an async body |
| `thread::spawn(work)` | Worker handle for a synchronous callable | `.join()` |

An ordinary Future has no `join()`. Declare a function that waits on one
`async` and apply the same rule to each waiting caller. At a synchronous
boundary, explicitly launch the outer job with Babi and join its handle.
In the example, `process` creates the batch inside the job, so `fill` can
give the vector back to its caller. Launching `fill(batch)` directly would
try to retain a temporary partial acquisition.

**Suspension is not a scope exit.** Await consumes the Future. A completed
result can still carry acquisitions permitted by the original async
signature. All others are settled. The result has storage separate from
the Future state. Dropping an unstarted local Future settles its captures
without running the body. An outstanding launched job must finish when
its handle ends. The implicit wait destroys the unused result, including
an `Err`. Wait explicitly if that error matters.

A closure acquires its captures when created. Scalar captures copy during
initialization. An ordinary closure is a synchronous boundary. Babi jobs
and OS threads require definitive, transferable work. The send check
accounts for captures and state kept across suspension. A non-send local
that ends before suspension contributes no stored state at that point.
The async keyword alone imposes no thread transfer.
[Async execution](ASYNC_RUNTIME.md) and [the async guide](../docs/guides/ASYNC_API.md)
describe providers and the separate blocking and async library APIs.

## Other declarations you will encounter

| Spelling | Meaning |
| --- | --- |
| `#(type: T)` | Declare a generic type parameter on a function, method, struct or enum. |
| `#(type: I is i32 \| i64)` | Each instantiation selects one allowed type. There is no implicit conversion between alternatives. |
| `#(type: T with { fn eq(self: read, other: read Self) bool; })` | Require the declared operation and its contracts. `Self` denotes `T` here. `is` and `with` can be combined. |
| `extend u32` | Std can attach methods such as `eq` and `hash` to primitive types. This facility is restricted to std. |
| `pub` | Make a declaration available outside its defining module. An unmarked member is accessible within that module. |
| `fn initial_count(self: read) usize: 0;` | A method with a single expression body. Here `0` is the returned value. |

[Type constraints](../docs/stages/58-type-alternatives.md) select eligible
types. [Primitive extensions](../docs/stages/117-primitive-extensions.md)
supply ordinary methods. The concrete bodies still undergo type checking.
A type argument or marker never grants access to a masked value.

## What the compiler can promise

**Checked code.** At a call, evaluate and acquire the receiver first, then
the arguments from left to right. An earlier argument can make a later one
unavailable. The compiler checks every reachable path. When an acquisition
could select overlapping storage and disjointness is required, the program
must make the separation provable. For dynamic operations such as indexing,
the running program still enforces the applicable bounds. Fatal failures
and recoverable `Result` values have different contracts.

**Native code.** `unchecked` is an explicit boundary for `@c`, `@c++` and
`@asm`. `addrof(value)` forms a scoped, fixed `Address<T>` and masks its
source immediately. `valueof<T>` gives access to the same acquisition.
A constant address binding prevents redirection. It does not make
the target immutable. Native code must respect the actual storage, bounds,
type and access contract. The compiler cannot protect a program from
arbitrary native behavior. See [native blocks](../docs/stages/65-native-blocks.md).

**Compilation.** The compiler resolves names and types, validates legal
ownership transitions, then plans memory from execution flow. Generated
C++ implements the selected operations and cleanup. It does not need to
recreate the compiler's owner stacks. The conceptual stack in the first
example and the physical datastack serve different purposes. See the
[compiler pipeline](../docs/stages/README.md) and
[backend boundary](../docs/stages/128-backend-boundary.md).

### Current limits and proposals

- **Provisional.** A constant is always read-only. Scalar materialization
  creates an independent value. Direct assignment of a `str` constant to
  a variable is restricted. This [constant policy](../docs/stages/37-constants-recursive-contracts.md)
  remains under review.
- **Implemented, open to refinement.** Use `from`, `leaves` and `inherits`.
  Older `#(return: ...)` examples are obsolete. The proposed `holds` clause,
  [call-site retain](RETAIN.md) and [automatic error absorption](../docs/design/error-absorption.md)
  are outside the current language.
- **Implementation limits.** A design document can describe more than the
  compiler accepts. For example, current storage providers target growing
  sequences. Check the [implementation checklist](../compiler/README.md#compiler-pipeline-checklist)
  and [issue ledger](../docs/ISSUES.md) for specific limits.

When reading an unfamiliar program, start with the operation and its
signature. Identify the exact part acquired, its active label, any
restriction on its use and the event that restores or destroys it.
Then check what the result carries across that event. Those questions
also apply to closures, error paths, loop exits and suspended work.
