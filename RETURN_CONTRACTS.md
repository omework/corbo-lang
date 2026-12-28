# Callable ownership contracts

**Mixed implementation status.** `inherits` is implemented. The other new spellings remain design work. `from` describes a result's
relationship to inputs. `inherits` carries an input's existing constraints
into a distinct result. `leaves` describes temporary structural subtraction
from an input. A `drops` method ends the receiver's lifetime on completion.
`drops required` selects the default method for implicit destruction.
These contracts belong in the signature. None introduces a source reference.

For identity and partial acquisitions the current [grammar](src/corbo.ebnf) still uses `#(return: ...)` as described
in [Stage 83](docs/stages/83-return-annotations.md). The examples below show
the new design. The [launch and wait contract](ASYNC_RUNTIME.md#approved-decision--choosing-execution-and-waiting)
uses `drops required` for spawned work and supersedes implicit detachment.
The [execution backend](docs/stages/121-async-execution.md) still implements
the earlier behavior.

## Syntax and placement

```corbo
fn identity(value: Data) Data from value {
    return value;
}

fn choose(flag: bool, a: Data, b: Data) Data
    from a | b {
    if flag { return a; }
    return b;
}

fn pair(a: Left, b: Right) (Left, Right)
    from (a, b) {
    return (a, b);
}
```

Place `from`, `inherits` or `leaves` after the result type, before the body, without a colon. A short
clause can stay on the signature line. Methods use `self` for the receiver.
Constructors have an implicit result, so their clause follows the parameter
list, as in `new(value: retain Data) from value { self.value = value; }`.

The caller reads the relationship directly from the signature. For example,
`fn identity(value: Data) Data from value` lets the caller track the
acquisition of `value` through the result. A relationship alone does not
specify the physical placement of a result or the timing of cleanup.

## General relationships with `from`

A named input identifies a permitted source of the result or of an ongoing
ownership relationship carried by the result. This preserves storage identity,
scope limits and outstanding acquisitions. Equal copied contents alone do
not establish a relationship. A newly constructed wrapper may
contain an input and therefore have a return relationship despite its fresh root.
[CORE-07](RULES_REVISION.md) still requires definitive ownership of struct
fields. Declaring an input as a return source cannot authorize a field to
owe restitution to that input’s owner.

- `from value` permits a relationship with that input.
- `from a | b` permits a relationship with either input.
- `from (a, b)` groups both relationships together.

Names refer to formal inputs, including a method receiver. Symbols and parameter
positions are saved during resolution; ownership and later passes must not look
names up again. Return types, argument qualifiers and these relationships form
one saved callable interface, including when a callable is used as a value.

The clause is declared at the function definition and describes permitted
source paths. It may be broader than the paths actually used by the body.
Conformance requires every actual return relationship to be permitted; it does
not require every declared alternative to occur. `a | b` is a complete, valid
definition-level contract without a flag-to-source mapping.

The `from` clause describes source relationships only. Conditional `when`
clauses have been removed and are rejected by the grammar. An input Boolean,
even one known at compile time, does not associate an alternative with that
Boolean's value. `when` remains an ordinary identifier and may itself name an
input source.

Caller policy is deliberately conservative: while a returned acquisition is
alive, each permitted input source is potentially masked. Unconditional access
must be valid for every remaining possibility. With an unresolved `a | b`, neither
input can be accessed unconditionally. Actual runtime ownership still masks only
the selected input. The clause supplies no flag-to-source refinement. This
restriction makes the cost of a broad contract visible and encourages clear
ownership flows.

Omitting all relationship clauses on a named callable declares an independent
result. A `leaves` clause itself ties the subtracted parts to the result.
Scalar assignment copying is unchanged. Passing or returning a scalar still
follows the ordinary acquisition rules. Returning a scalar parameter itself
is not silently converted into a copy.

An explicit `from` clause permits an input source without requiring that source
on every return path. Independent results remain permitted. Thus `value` accepts
an input-carrying path and a fresh independent path. For `(a, b)`, a path carrying
inputs must carry both together; it may instead be fully independent. A path
carrying only `a` does not satisfy `(a, b)`.

Field paths are approved, including nested fields and method receivers:

```corbo
fn get(self) i64
    from self.value {
    return self.value;
}

fn pair(a: Left, b: Right) (Item, Item)
    from (a.left, b.right) {
    return (a.left, b.right);
}
```

`a.left | b.right` keeps these two exact sources as alternatives. A field source
is not its parent or its sibling. Returning `a.left` does not establish that the
result contains all of `a`. Returning `a` establishes its descendants too, but
cannot satisfy a declaration permitting only `a.left`: the parent carries more
than that source. Ordinary same-type bounded narrowing retains its existing
identity/bounds rules.

## Whole receivers and explicit indirection

For the [dereference protocol](HANDLE.md), `from self` covers the
receiver's active acquisition, including access through `*self`. A live
result carrying the acquisition prevents reuse of the whole receiver.
The callee must establish the actual bound target for every successful
dereference. A fresh value of the same type cannot satisfy that operation.
The physical projection through the address field stays internal.

A `scope` result limits a fresh holder to its caller's current scope.
The result's relationship separately identifies the acquisition. For
example, [Pool.get](stdlib/src/collections/pool.crb) selects an item
inside `self.slots`. The scope limit controls when the holder must end.
The selection controls what other calls may access. Neither can widen an
existing limit. See [Stage 116](docs/stages/116-caller-scope.md).

A constructor such as `Handle::new(value)` uses `from value`.
The result owns its address binding and continues the target acquisition
until the holder ends. Returning the holder never lifts its scope limit.

## Constraint inheritance with `inherits`

**Implemented** in [Stage 127](docs/stages/127-inherits.md). `inherits input` names a
formal parameter or the receiver. The result has its own identity and
inherits the constraints the input already carried on entry. It does
not acquire the input itself for the lifetime of the result.

```corbo
pub fn mutex(self) scope Mutex<T> from self {
    return Mutex<T>::new(self);
}

pub fn clone(self: read) scope Mutex<T> inherits self {
    return Mutex<T>::new(self);
}
```

In the [mutex design](STORAGE.md#scope-and-sharing), `state.mutex()`
establishes a temporary acquisition of the state. While it is live,
calling `state.mutex()` again conflicts. Calling `a.clone()` instead makes
a distinct descriptor tied to that same acquisition. The temporary
`read` on the receiver ends when the call returns. Both descriptors
remain usable. A clone of a clone carries the same original dependency,
even when the intermediate descriptor ends first.

- Preserve the acquisition's identity, exact target, bounds, scope limits,
  persistent access restrictions and the conditions under which they hold.
  A fresh `scope` result also obeys its own caller scope. No limit can widen.
- Keep one existing restitution obligation. Creating or ending a dependent
  descriptor neither pushes another owner of the target nor independently
  restores it. Keep the target masked until every dependent use has ended.
- Inheritance grants no access rights, permission to copy a payload,
  exemption from `send`, or ability to duplicate an exclusive acquisition.
  For a mutex, only successful locking permits guard access. A call-local
  read restriction must neither leak out nor erase a pre-existing one.
- Carry the relationship through delegating constructors and helpers.
  The private clone constructor declares
  `new(source: read Mutex<T>) inherits source`.
  Completing constructor initialization establishes the declared mask
  membership on the actual descriptor. A forwarding method or function
  must return a descriptor carrying that input's constraints on every
  successful path. Merely declaring the clause on a helper or copying
  an unchecked address cannot establish the proof.

### One masking set per acquisition

The compiler resolves `inherits` to one input position, including the
receiver. The source must already be a live input. In the ownership
state each acquisition layer acts as a `HashSet` of live masking
identities. The ordinary exclusive acquisition supplies the first member.
Adding a descriptor adds a member at that layer, never a new acquisition
of the target. An ordinary temporary acquisition still pushes a layer.
Only its exclusive owner has the original access rights.

```text
state.mutex()    [{state}, {a}]
b = a.clone()    [{state}, {a, b}]
c = b.clone()    [{state}, {a, b, c}]
end a            [{state}, {b, c}]
end b            [{state}, {c}]
end c            [{state}]
```

Moves transfer membership. End removes only that member and the last
removal exposes the predecessor exactly once. Preserve guards for each
membership, including when a branch adds a clone and another branch
does not. A clone of a clone joins the original set directly. Each
inherited constraint retains its own target and bounds. Never extend
the source scope or relay a call-only read restriction. No runtime
owner sets, counters or descriptor chains are required.

## Structural subtraction with `leaves`

```corbo
fn at(data: [i64], i: usize) i64
    leaves data - [i] {
    return data[i];
}

fn parity(data: [i64], i: usize) i64
    leaves data - [i % 2] {
    return data[i % 2];
}

fn extract(data: Data) Item
    leaves data - .item {
    return data.item;
}

fn split(self) (ReadHalf, WriteHalf)
    leaves self - (.reader, .writer) {
    return (self.reader, self.writer);
}
```

For an indexed receiver the short signature is
`fn index(self, i: usize) T leaves self - [i]`. Calling `self[i]` inside
that method would call it recursively. The concrete
[Vector implementation](stdlib/src/collections.crb) selects `self.data[i]`.
The precise nested-path spelling is an open decision below.

Read `leaves data - .item` as “the caller keeps the previous availability
of data except for item while the result carries it.” The right side is a
path relative to the named input. Parentheses subtract the listed components
together. The minus sign operates on availability. It never removes an
array element, changes a length, copies the value or physically moves bytes.

For `leaves self - [i]`, freeze the selected position using the receiver and
the entry value of `i`. In `[i % 2]` compute the key before comparing it with
other live selections. A second acquisition of the same storage requires
proof of disjointness. Equal indices on different storage are independent.
A whole-input operation conflicts with any outstanding part it needs.
Moving the result carries its obligations. Restitution restores only the
corresponding positions, preserving every other outstanding acquisition.

```corbo
{
    let a := parity(data, 0);
    let b := parity(data, 3);
    // parity(data, 2) would select the same element as a.
}
let c := parity(data, 2);
```

The example requires at least two initialized elements. Its first two keys
are 0 and 1. After the block restores both items, key 0 is available again.
A direct `data[0]` acquisition conflicts with the same live key. Distinct
variable names alone prove nothing. If the compiler cannot establish
disjointness, it rejects the second acquisition at compile time.

The existing uniqueness checker recognizes integer parameters, integer literals,
integer constants and arithmetic with `+`, `-`, `*`, `/` and `%`. The body
must justify its key by a matching built-in sequence projection. Equivalent
expressions requiring algebraic reasoning and arbitrary helper calls do not
supply this proof. See [Stage 83](docs/stages/83-return-annotations.md) for
the conservative verification boundary. Bounds, initialization, input modes
and definitive field ownership still apply.

## Consuming methods and destruction

The following illustrative method signatures show two ways to finish an
execution. The marker follows the return type, or the parameter list when
the method returns no value.

```corbo
pub fn join(self) T drops required

pub fn cancel(self) drops
```

Any type may declare multiple `drops` methods. Each consumes the receiver.
The method can use it during the call and produce a result. When the method
finishes, the receiver is destroyed exactly once. A second call through the
consumed binding is invalid, even if it names a different method.

`required` is valid only immediately after `drops`. At most one method per
type may declare `drops required`. If a live value reaches destruction
without an explicit consuming call, the compiler invokes that method
automatically. Completing **any** `drops` method bypasses the implicit call,
including during the destruction triggered by the default method itself.
Ordinary cleanup still runs exactly once. A type with only plain `drops`
methods has no implicit method selection.

In the example, explicit `join()` returns the result to the caller.
Explicit `cancel()` ends the receiver without a subsequent `join()`.
If neither is called, destruction invokes `join()` once. The example
illustrates dispatch only and does not add a cancellation API to std.
Moving the receiver transfers responsibility to its new owner. A temporary
acquisition ending in restitution does not trigger destruction.

For spawned executions the default operation is completion. If a live handle
reaches the end of its owning scope, cleanup waits for the execution, even
when it has no scoped captures. This removes implicit detachment. Scope
exit can block, including when `main` ends. A required join cannot release
a worker's inputs early. Ordinary restitution and finalization still apply
to the completed result and to anything it carries.

An explicit `join()` or supported `.await` consumes the execution and
delivers its result to the caller. Neither leaves a second join pending.
An implicit join destroys the unused result exactly once through ordinary
finalization. For `Result<T, E>`, this includes the active payload in
both `Ok` and `Err`. An unused `Err` is neither propagated nor treated as
a fatal failure. Callers that need to handle it must wait explicitly.
This completion requirement applies to spawned work. Dropping an unstarted
lazy Future does not start it.

For `babi::spawn`, the same `JoinHandle<R>` can be joined synchronously
or awaited in an async body. Both consume the handle exactly once. The
provider may already have finalized the original Future before either
wait. The handle preserves the right to collect the result. It does not
require the entire completed Future to remain alive.

### Proposed ownership relationship with `holds`

The proposed `holds input` clause would express that a result assumes
definitive ownership and destruction responsibility for a retained input.
An earlier example used `holds future` on `babi::spawn`. That would keep
the Future tied to the handle's destruction even though the provider can
finish it earlier. The launch contract therefore does not depend on that
proposal. The same distinction applies to a thread's synchronous callable.
Whether a separate `holds` clause is needed remains open.

## Decisions still open

1. **Selection syntax and migration.** Can a relative path continue through
   another field or index, as in `leaves self - .data[i]`? Keep a way to
   describe an unspecified proper descendant. Babi's [completion helper](stdlib/src/babi/launch.crb)
   currently uses `#(return: partial future)`, and [variant selection](tests/support/backend_partials.rs)
   can reach different payloads. Decide the fallback spelling, whether
   `from` and `leaves` can coexist and what to do with old spellings.
   Contextual keywords would preserve existing parameter names such as
   `from` in [file seeking](stdlib/src/io/file.crb).
2. **Conditional subtraction.** Does `leaves` require the indicated acquisition
   on every successful return, or can an independent outcome such as `None`
   leave the whole input available? `from` already permits independent paths.
3. **Implicit call restrictions.** Specify the receiver contract, whether
   the default method must be synchronous and callable without additional
   arguments, and its order relative to `clean()`.

## Validation and stages

Test implicit completion when an async parent exits with a child queued
on the same single Babi worker. The existing [runtime wait loop](stdlib/native/runtime/src/async.cpp)
lets the waiting worker poll queued work. Preserve that progress guarantee
when lowering required waits, including during cancellation. No additional
language rule is needed for this scheduling case.

The AST must retain each clause and its original CST and locations. Resolve
formal positions, field symbols and selection operands once. Preserve them in
saved callable signatures through generic specialization, feature checks and
callable values. The caller applies that signature without inspecting the
callee body. Check the body independently against every declared relationship.

Lower structural selections through the existing region, overlap, owner-stack
and restitution operations. Track live and consumed receivers in the evolving
ownership state across branches, transfers and suspensions. Finalization must
schedule the default call only on paths that still own a live receiver,
before releasing any storage it can access. Use the same execution flow for normal exits, early returns,
propagation, replacement and cancellation. The backend consumes validated
calls and cleanup actions. It must never infer a contract from a method name.
The clause alone proves neither physical placement nor completion.
