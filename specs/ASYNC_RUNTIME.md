# Async execution and OS threads

**Design and implementation status.** The launch and wait contracts below
include the approved `JoinHandle` and `drops required` revision. The
[current implementation](../docs/stages/121-async-execution.md) uses completion
Futures for all three entry points. An outstanding launch now waits at
destruction. The public design uses `JoinHandle` as the role of that
completion value. The current implementation keeps its generated type.
See [method lifecycle](../docs/stages/129-method-lifecycle.md).

## Approved decision — execution and provider boundary

Multiple providers can run concurrently in one program. Babi ships with
the standard library. Lagos illustrates a user package. Applications call
each provider directly. There is no global provider selection or installation.

Each provider manages its own workers, queues, pending Futures, wake
notifications, rescheduling, completion and shutdown. The compiler generates
the state machine and its poll and cleanup operations. The provider that
accepted a submission drives that Future throughout its lifetime.

There is no mandatory provider constraint. Babi's `start`, `spawn`,
`spawn_blocking` and `shutdown` names are a convention. Other packages
can expose their own functions, such as `lagos::schedule`. The usual type,
ownership and execution checks apply to each call. Providers
queue uniform scheduling descriptors and handle resumption internally.
The contract exposes no `wake` method or `Task` type. The [implementation guide](../docs/stages/121-async-execution.md) describes
how a provider submits a Future and keeps its queue alive.

`std::thread` owns explicit OS threads. `thread::spawn(work)` runs a
synchronous callable on its own thread. Its owner calls `worker.join()`.
Thread creation, execution and joining remain independent of all async
providers.

## Approved decision — application launch API

Applications name the provider explicitly when launching work. With Babi,
use `babi::spawn` and `babi::spawn_blocking`. With Lagos, use `lagos::spawn`
and `lagos::spawn_blocking`. This supersedes the shared launch entry points
previously proposed in `std::runtime`.

```corbo
use std::babi;
use lagos;

fn main() {
    let download = babi::spawn(fetch());
    let calculation = lagos::spawn(compute());

    let data = download.join();
    let result = calculation.join();
}
```

Explicit OS threads continue to use `std::thread::spawn`.

## Approved decision — choosing execution and waiting

Choose the launch operation by the work to run. Choose how to wait by
the calling context. Submission accepts work for execution immediately.
The worker may first run later. Waiting collects the result of that same
execution and never submits it a second time.

| Operation | Work | Returned value | Typical wait |
| --- | --- | --- | --- |
| `babi::spawn(fetch())` | Babi schedules a Future | `JoinHandle<R>` | `.join()` in sync code or `.await` in async code |
| `babi::spawn_blocking({ return read_file(); })` | A dedicated worker runs blocking work | Completion Future yielding `R` | `.await` in async code |
| `thread::spawn(work)` | An independent OS thread runs a synchronous callable | `JoinHandle<R>` | `.join()` |

These are usage patterns. In particular, `babi::spawn` is available inside
an async body. Submit independent operations before waiting for either.

```corbo
async fn process() {
    let users = babi::spawn(fetch_users());
    let orders = babi::spawn(fetch_orders());

    let user_data = users.await;
    let order_data = orders.await;
}
```

Both operations can make progress while the parent awaits the first.
Creating two ordinary lazy Futures alone would leave both undriven.
In contrast, `spawn_blocking` keeps blocking work off the worker polling
the parent. The parent can suspend until that work completes.

```corbo
async fn load() Data {
    let pending = babi::spawn_blocking({
        return read_file();
    });
    return pending.await;
}
```

An ordinary Future acquires inputs at creation and starts executing only
when driven. A completion Future represents work already submitted.
The [consuming method rules](RETURN_CONTRACTS.md#consuming-methods-and-destruction)
apply to outstanding spawned work even when its completion is represented
by a Future. Dropping an ordinary undriven Future never starts its body.

## Approved decision — worker startup

By default, Babi creates its worker pool on the first `babi::spawn`.
An application can call `babi::start()` to have workers ready before
its first submission. Both paths initialize the same pool. Starting one
provider has no effect on another provider's workers or configuration.

```corbo
fn main() {
    babi::start();
    lagos::start();
}
```

Local Future execution and standalone OS threads do not start Babi's pool.

## Approved decision — an async block is an anonymous future

```corbo
let execution = babi::spawn({
    let data = fetch().await;
    return data;
});
```

In this context the block creates a future, just as calling an anonymous
async function would. The block body runs when the executor first drives
that future. Even a block that never suspends is async in this position.
An ordinary block elsewhere keeps its existing meaning.

Each async block has its own concrete compiler-generated future type. Two
blocks returning the same type can capture different values and require
different layouts. There is no separate `AsyncBlock<R>` type, wrapper or
second state machine. A named async call and an inline async block use
the same future machinery.

Captures are acquired at creation under the existing capture rules.
Suspension preserves live scopes, owners, restrictions and outstanding
restitution. Apply the existing send checks to captures and state held
across suspension when execution can cross threads. Preserve the planned
result binding, cleanup and any obligations carried by the result.

A bare argument block creates the anonymous Future. Use a synchronous
closure such as `|| { return work(); }` to submit a callable to `thread::spawn`.

## Approved decision — runtime ownership and scheduler queues

The accepting provider owns each submitted Future throughout execution, including
while it is pending. Its concrete state machine stays at its fixed address.
The provider controls execution order through a queue of uniform scheduling
descriptors. One queue can therefore schedule Futures with different frame
layouts and result types.

Enqueuing or removing a descriptor changes which work can run. It neither
transfers ownership of the state machine nor relocates its captures or
result storage. Only one worker may poll a given Future at a time.

For example, when a socket read returns Pending, Lagos keeps the Future
alive while its descriptor is absent from the ready queue. Once the socket
is ready, Lagos schedules the same Future again internally, even if Babi
has started in the meantime.

## Approved decision — identity of a live Future

The compiler derives a static name from the Future's definition and the
calling context, including its construction site. Pair that name with the
fixed address of the live Future frame. The address stays internal to the
runtime. Scheduling, suspension and resumption preserve both parts.

For example, two iterations of the same loop can create concurrent Futures
named `main::fetch@1`. Their frame addresses distinguish the two instances.
The spelling is illustrative. The name can be shared across all executions
of the site.

The same site can later reuse the same datastack address. The pair alone
cannot distinguish successive lifetimes at that address. Before reuse, the
runtime must ensure that old queue entries and wake notifications cannot
act on the next occupant. The provider removes each queue entry before
polling it. External notifications use revocable wake identities. Completion
invalidates the old identity before storage can be reused.

## Revised decision — waiting on a Future

An ordinary async call produces a lazy Future. Its caller must be async
to wait for it with `.await`. Synchronous code can launch work through
a provider and call `.join()` on the returned task handle. The previous
local `fetch().join()` rule is superseded. Type analysis rejects such a call,
including through a generic helper. A custom provider that returns the original
Future preserves its await-only contract. A provider may expose its own
nominal handle with a declared method.

An async call creates a Future without driving it. A caller that needs the
result uses `.await` and is therefore async itself. Continue up the call chain
until a synchronous caller launches the transferable outer job and joins its
handle. Neither creating a Future nor discarding it implicitly starts Babi.

In the [Batch example](../examples/ownership/batch/src/main.crb), Babi
launches `process()`. That task owns the batch and awaits `fill(batch)`
locally. Passing `fill(batch)` directly to `spawn` would violate the
`retain send` contract because the vector must be restituted.

## Approved decision — fatal launch failure

Provider `spawn` and `spawn_blocking` calls and `std::thread::spawn` return
their completion values directly. If a launch fails, the program stops at the
point of failure. This includes scheduler rejection, inability to start
any required worker and failure to create a dedicated OS thread. Busy
workers can still accept queued work.

The caller never receives a handle for a rejected submission. Waiting
adds no launch-error layer to the Future's declared result. If `fetch`
returns `Result<Data, Error>`, its application error remains recoverable.

## Approved decision — spawned captures and storage lifetime

Provider `spawn` and `spawn_blocking` calls and `std::thread::spawn` require
`retain send` on the submitted work and its captures. Each capture must
be definitively owned and eligible for transfer. Retaining a descriptor
cannot erase an existing obligation to restitute a captured value. These
rules apply even when the caller intends to wait. Direct local execution
keeps its ordinary acquisition and restitution rules.

The execution owns its captured values. A shared abstraction such as
`Mow` manages its own internal lifetime and synchronization. The scheduler
needs no special resource management for that abstraction.

Memory planning selects storage before construction, preserving fixed
addresses throughout execution. Count explicit waits and guaranteed
implicit waits on every exit. A transfer of the handle carries the pending
wait and cannot extend the permitted scope of a capture.

| What the planner can prove | Placement |
| --- | --- |
| Every path waits before the scope exits | Caller datastack, with ordinary scope reclamation |
| Execution can outlive that scope | Dedicated runtime-owned static datastack for the frame and separate result reservation |

Placement must also cover the lifetime of retained captures. No live value
is relocated when the handle leaves scope.

A worker's frame placement cannot extend a captured resource's scope.
Under the approved [mutex sharing rules](STORAGE.md#scope-and-sharing),
a worker may hold a cloned `Mutex<T>` from a nested scope only when its
release and that of any further shares are guaranteed before the scope
is reclaimed. This applies to every execution path. A transfer with
`retain send` preserves the original scope limit.

The provider can finalize the completed state machine once execution
finishes and no worker can still access it. Preserve the result binding and
everything it carries until collection or destruction. Finishing the Future
and consuming its handle can happen at different times. Reclaim storage
only when its last live use and cleanup have ended and the stack can
safely release it.

An explicit wait consumes the completion value and transfers the result.
Destruction of an outstanding completion value waits once and destroys
the unused result, including an `Err` payload. This supersedes implicit
detachment. A long-lived worker waiting for channel input must be able to
finish before joining, for example by closing the sending side first.

## Approved decision — program termination

`main` is the outermost scope. Its ordinary destruction obligations run
before it returns. A live join handle in that scope can therefore delay
program termination. There is no separate provider-wide drain after
`main` returns.

```corbo
fn main() {
    let download = babi::spawn(fetch());
    // Implicit join at scope exit. The unused result is finalized.
}
```

The [scope-bound placement policy](MEMORY_ALLOCATION.md#471-scope-bound-mutex-storage)
requires shared storage to remain valid through the worker's last access.
The earlier detached-worker example does not apply to a handle subject
to required completion.

## Approved decision — one-word scheduling descriptor

A queue entry is one machine word, the internal address of a stable execution
record. That record holds the bounded frame and a pointer to a static
definition shared by executions at the same construction site. The definition
contains the compiler-generated name and the poll, take and drop callbacks.
Polling an entry requires no identity-table lookup. The provider keeps the
record alive through the last queued or running use. Queue access grants no
source-level address or second ownership of the frame.

## Invariants

Future creation acquires inputs. Local execution permits non-send futures.
Cross-thread work requires send state and results. The result uses its
original planned binding, including any restitution relationship.
The frame, captures, workspace and result storage must remain valid until
the worker has stopped accessing them. Keep scheduling and thread
implementations in std and use compiler-generated code for typed state
machines and their destruction.
