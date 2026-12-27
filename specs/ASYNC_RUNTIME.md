# Async execution and OS threads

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
The contract exposes no `wake` method or `Task` type. The [implementation guide](docs/stages/121-async-execution.md) describes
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

## Approved decision — local execution

In synchronous code, `fetch().join()` consumes a fresh Future, drives it
on the calling thread and returns its declared result. This works for
non-send state. Arguments belong to the async call, as in
`fetch(input).join()`. Local execution needs no Babi import or launch
request. The existing result binding and restitution rules apply.

## Approved decision — fatal launch failure

Provider `spawn` and `spawn_blocking` calls and `std::thread::spawn` return
execution handles directly. If a launch fails, the program stops at the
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
addresses throughout execution. A wait on only one branch leaves open
the possibility that the execution outlives the caller's scope.

| What the planner can prove | Placement |
| --- | --- |
| Every path waits before the scope exits | Caller datastack, with ordinary scope reclamation |
| Execution can outlive that scope | Dedicated runtime-owned static datastack for the frame and separate result reservation |

Placement must also cover the lifetime of retained captures. No live value
is relocated when the handle leaves scope.

Dropping an unwaited handle relinquishes the right to collect the result.
Execution can continue independently until the program exits. When the Future itself returns, finalize
locals and captures according to the ordinary rules and destroy the completed
state machine. If the handle was abandoned, destroy the unused result exactly
once. If completion came first, keep the result available until consumption
or abandonment. Reclaim the dedicated datastack only after all uses of its
storage and required cleanup have ended.

## Approved decision — program termination

`main` is the outermost scope. When it returns, the program terminates.
Outstanding work cannot keep the process alive. A provider must not
implicitly wait for every submitted Future to finish at program exit.

```corbo
fn main() {
    babi::spawn(fetch());
}
```

Here `fetch()` might never reach its first poll. If its completion matters,
the caller must wait explicitly before returning from `main`. Dedicated
storage lets work outlive an inner scope only within the program's lifetime.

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
