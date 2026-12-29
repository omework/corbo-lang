# Callable ownership contracts

**Implemented result clauses.** `from` describes a result's
relationship to inputs. `inherits` carries an input's existing constraints
into a distinct result. `leaves` describes temporary structural subtraction
from an input. The independent method properties `drops` and `required`
describe what happens to the receiver and what must run before destruction.
These contracts belong in the signature. None introduces a source reference.

The [grammar](../compiler/src/corbo.ebnf) accepts `from`, `leaves` and `inherits` on
functions, methods and constructors. The old result annotation is rejected.
[Stage 83](../docs/stages/83-return-annotations.md) describes the pipeline.

**Method lifecycle.** The compiler accepts `drops` and `required` independently
after the result clauses. [Stage 129](../docs/stages/129-method-lifecycle.md)
describes the shared call and cleanup machinery. The [launch and wait contract](ASYNC_RUNTIME.md#approved-decision--choosing-execution-and-waiting)
applies required completion to spawned work. The current std representation
uses generated completion Futures for these handles.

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

The approved design replaces `#(return: ...)` with relationship clauses.
Place them after the result type, before the body, without a leading colon.
Separate clauses with commas. A short clause can stay on the signature line.
The comma in `from (a, b)` groups inputs within one clause. A top-level
comma starts another clause.

Method properties follow a single colon after all result relationships,
or immediately after the result type when there are no relationships.
For a method without a result type the colon follows the parameter list.
Separate properties with spaces. These illustrative signatures show the
two separators together and independently.

```corbo
fn collect(a: Data, b: Buffer) (Data, Item)
    from a, leaves b - .item

pub fn finish(self, value: Data) Data from value: drops

pub fn join(self) T: drops required

pub fn flush(self): required
```

Methods use `self` for the receiver.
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

By default, omitting all relationship clauses on a named callable declares
an independent result. [Forwarding an awaited result](#future-completion)
preserves its existing contract without declaring a new relationship.
A `leaves` clause itself permits a relationship with the selected parts.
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
example, [Pool.get](../stdlib/src/collections/pool.crb) selects an item
inside `self.slots`. The scope limit controls when the holder must end.
The selection controls what other calls may access. Neither can widen an
existing limit. See [Stage 116](../docs/stages/116-caller-scope.md).

A constructor such as `Handle::new(value)` uses `from value`.
The result owns its address binding and continues the target acquisition
until the holder ends. Returning the holder never lifts its scope limit.

## Constraint inheritance with `inherits`

**Implemented** in [Stage 127](../docs/stages/127-inherits.md). `inherits input` names a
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

A same-type peer returned through `inherits self` can outlive the
descriptor used to create it only when each exit proves the identical
external target through the same field of the read receiver. The
original state and any stricter scope limits still apply. A guard has a
different type and keeps its receiver limit. A temporary projection
through its duplicated location masks the guard until restitution.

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
[Vector implementation](../stdlib/src/collections.crb) selects `self.data[i]`.
Vector declares `leaves self - .data[i]`. [Pool.get](../stdlib/src/collections/pool.crb)
declares `leaves self - .slots[i]`. The field identifies the sequence
whose element is unavailable while the acquisition is live.

Read `leaves data - .item` as “the caller keeps the previous availability
of data except for item while the result carries it.” The right side is a
path relative to the named input. Parentheses subtract the listed components
together. The minus sign operates on availability. It never removes an
array element, changes a length, copies the value or physically moves bytes.

Like `from`, `leaves` describes possibilities. A lookup may return an item
on one path and an independent `None` on another. Until the caller can rule
out the acquisition, it must allow for that item being unavailable. The
independent path incurs no restitution obligation. Ending the result restores
only what the selected path actually acquired.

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
supply this proof. See [Stage 83](../docs/stages/83-return-annotations.md) for
the conservative verification boundary. Bounds, initialization, input modes
and definitive field ownership still apply.

### Enum payloads under a named field

**Approved.** A method returning part of an active enum payload may name
the containing enum field in `leaves`. The caller treats that whole field
as potentially unavailable. No variant or payload selector is needed in
the signature.

The [nested variant example](../tests/support/backend_partials.rs) has a
`choice: Choice` field. `Direct` contains a `Leaf` and `Nested` contains a
wrapper with a `leaf` field.

```corbo
fn index(self, i: usize) Leaf
    leaves self - .choice {
    match self.choice {
        Choice::Direct(leaf) => { return leaf; }
        Choice::Nested(wrapper) => { return wrapper.leaf; }
    }
}
```

While the result carries either acquisition, the caller cannot reuse
`self.choice`. Other fields of `self` retain their previous availability.
The compiler checks that the selected `Leaf` lies within `self.choice`
and preserves the exact acquisition under the active variant. Restitution
returns the leaf to its original position exactly once. Naming the enclosing
field neither transfers the entire enum nor changes its active variant.

## Consuming methods and destruction

The two properties are independent. This supersedes the earlier rule that
`required` could appear only after `drops`.

Each type may declare **at most one** `required` method, including methods
that also declare `drops`. A type may have several `drops` methods. When
several operations must run in order, the author can call them from the
one required method. For example, a writer can call `flush()` and then
`release()` inside a required `close()`.

The following examples belong to different types. A writer can declare

```corbo
pub fn flush(self): required
```

An execution handle can declare both of these methods.

```corbo
pub fn cancel(self): drops

pub fn join(self) T: drops required
```

A `required` method may return any type or omit the result type. An explicit call
delivers the result to the caller. An implicit call finalizes its unused
result exactly once through the ordinary cleanup and restitution rules.

For now `required` is restricted to synchronous methods in std and
compiler-provided built-ins. An async method cannot be `required`.
Ordinary application types may still use `drops`. There is no
`required(order)` property. One required method can order its own work.

A required method with arguments must be called explicitly on every path
that destroys the value. Otherwise compilation fails at the unsatisfied
obligation. The compiler never invents arguments. A zero-argument method
can be inserted automatically.

A `drops` method consumes the receiver.
The method can use it during the call and produce a result. Completing the
method triggers destruction. The caller cannot use the consumed binding
again, even to call a different method.

`required` obliges the owner to call the method before destruction,
regardless of what triggers it. A different `drops` method cannot discharge
or bypass that obligation. If it remains outstanding, the compiler inserts
the required call while the receiver is still live. Calling
`flush()` with this property alone leaves the receiver live. A plain
`drops` method such as `cancel()` does not itself require an implicit call.

The obligation applies once per value lifetime on each execution path.
Once satisfied, it stays satisfied across mutations and ownership transfers.
The caller may still explicitly repeat a non-consuming method. A newly
constructed value starts with its own obligation, even in reused storage.

```corbo
writer.write(data);
writer.flush();
writer.write(other);
```

If `flush()` is `required`, the explicit call satisfies the obligation.
The second write does not cause the compiler to insert another flush at
destruction. A writer that needs to flush any remaining buffered data
can implement that policy in `clean()`.

For the execution handle above, an explicit `cancel()` has the following order.

1. Run the body of `cancel()` to completion.
2. Its `drops` property triggers destruction. Invoke the outstanding
   `join()` on the same live receiver.
3. Destroy the unused result of the implicit `join()` exactly once.
4. Finish ordinary receiver finalization exactly once.

An explicit `join()` satisfies its own obligation and delivers the result
to the caller. An implicit `join()` also satisfies the obligation. Its
`drops` property continues the destruction already in progress without
starting a second finalization or scheduling another join.

The illustrative `cancel()` does not add a cancellation API to std.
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

### Future completion

The caller reserves result storage separately before Future creation.
The Future keeps an internal result binding. Completion can also select
existing storage through that binding. Finalizing the frame preserves the
result and any acquisitions it carries from captured inputs. Other temporary
acquisitions are restituted. Collecting the result never extracts a field
from the frame or relocates the payload. See [memory allocation](MEMORY_ALLOCATION.md).

The async declaration defines the result
contract. When generating the Future, copy that resolved contract onto
its completion operation. Bind each formal source to the corresponding
capture, preserving field paths, alternatives and joint groups.

```corbo
async fn process(a: Data, b: Data) Data
    from a {
    return a;
}
```

The equivalent compiler-generated signature is shown schematically below.

```corbo
fn completion(self) Data from self.a
```

Here `self.a` identifies the original input through its capture. It says
where the acquisition originated, independently of the result's physical
placement. In this example the result keeps `a` masked and completion
restitutes `b`. An independent return path would carry neither acquisition.
The compiler applies the saved contract at `await` without inspecting the
async body again or exposing a new public method.

The [Babi completion helper](../stdlib/src/babi/launch.crb) has no clause
linking its result to the frame. The helper consumes the Future and
forwards the result of `await` with its existing ownership contract.

```corbo
#(type:F)
#(type:R)
async fn completion(future: retain send F) R {
    let value: R = future.await;
    check_result(value);
    return value;
}
```

For each concrete `F`, propagate the saved result contract of the original
async callable through `await`, the local binding and the forwarded return.
Preserve the actual source bindings, scope limits and restitution obligations
of the result. The temporary read by `check_result` leaves them intact.
This rule depends on forwarding the awaited value, never on a helper's name
or on the result type `R` alone.

## Deferred clause `holds`

**Decision.** Leave `holds` out of this migration. Reconsider it only if
a concrete API needs to guarantee that every successful result contains
a particular retained input. The existing `from` contract permits an
independent result.

The [buffered reader](../stdlib/src/io/buffered/buffered.crb) illustrates
why the existing rules suffice. Its constructor is

```corbo
pub new(stream: retain Handle<T>) from stream {
    self.stream = stream;
    self.window = Window::new();
}
```

`retain` transfers the handle definitively. `from stream` permits the
result to carry the handle's existing relationship to the underlying stream.
The assignment installs the handle in a definitively owned field under
CORE-07. Ordinary field finalization destroys the stored handle and ends
its acquisition of the stream.

Spawned work also needs no `holds` clause. A provider can finalize the
Future, or a worker can finish its synchronous callable, before the caller
collects the result. The join handle preserves the right to collect that
result without extending the lifetime of the completed work.

## Finalization order

1. Complete any outstanding required operation while the receiver is live.
2. Finalize the unused result of an implicit call, including an error payload.
3. Run the receiver's `clean()` if present.
4. Finalize its fields using the ordinary destruction order.
5. Release the storage when the memory plan permits it.

An explicit consuming call completes its body before this sequence.
Temporary restitution alone does not start it. A synchronous join can
complete pending work even when its caller is async.

## Validation and stages

Test implicit completion when an async parent exits with a child queued
on the same single Babi worker. The existing [runtime wait loop](../stdlib/native/runtime/src/async.cpp)
lets the waiting worker poll queued work. Preserve that progress guarantee
when lowering required waits, including during cancellation. No additional
language rule is needed for this scheduling case.

The AST must retain result clauses and method properties separately with
their original CST and locations. Preserve existing parameter names such
as `from` in [file seeking](../stdlib/src/io/file.crb). Resolve
formal positions, field symbols and selection operands once. Preserve them in
saved callable signatures through generic specialization, feature checks and
callable values. The caller applies that signature without inspecting the
callee body. Check the body independently against every declared relationship.

Lower structural selections through the existing region, overlap, owner-stack
and restitution operations. Track live and consumed receivers in the evolving
ownership state across branches, transfers and suspensions. Finalization must
schedule a required call only on paths with a live receiver and an outstanding
obligation, before releasing any storage it can access. Use the same execution
flow for normal exits, early returns,
propagation, replacement and cancellation. The backend consumes validated
calls and cleanup actions. It must never infer a contract from a method name.
The clause alone proves neither physical placement nor completion.
