# 121 — Future execution, Babi and OS threads

[Async execution decisions](../../specs/ASYNC_RUNTIME.md) govern the public contract.
[Stage 39](39-async-validation.md) covers lazy acquisition and suspension.
[Stage 52](52-native-runtime.md) describes the native primitives.

## Entry points

| Source | Driver | Completion |
| --- | --- | --- |
| `fetch(input).await` | Enclosing async activation | Suspends the parent as needed |
| `babi::spawn(fetch())` | Babi poll pool | Execution handle, consumed by join or await |
| `babi::spawn_blocking({ return work(); })` | Dedicated blocking worker | Completion Future consumed by `.await` |
| `thread::spawn(work)` | Independent OS thread running a synchronous callable | Consuming join |
| `schedule(fetch())` in a user package | The provider that accepted this submission | Provider-defined interface |

Babi starts its pool lazily or through `babi::start()`. Repeated starts use
the same pool. Call `babi::shutdown()` after finishing its jobs. The current
implementation rejects shutdown with active Babi jobs and treats shutdown as
terminal for that pool. Explicit OS threads and other provider queues can
continue. The application chooses a provider at each call site.

## Which results can be joined?

A synchronous caller may create or pass a lazy Future. To consume its result
locally, the caller must be async and use `.await`. Each waiting caller follows
the same rule. A synchronous boundary can instead launch a transferable job
and join the execution handle. No implicit executor is inserted.

[Member selection](../../compiler/src/types/future_ops.rs) checks the saved
declaration of the generated type against the result of the resolved
`std::babi::spawn` or `std::thread::spawn` signature. Those signatures expose
private completion adapters. An ordinary async function, a deferred block
and the separate `spawn_blocking` completion have no generated `join`.
A nominal type can still declare its own method. The inference graph carries
the same declaration alongside the output slot for [generic waits](../../compiler/src/types/demands.rs),
so forwarding cannot grant a Future the ability to join. These checks run
before ownership, placement and C++ emission. The shared wait operations
still consume a valid handle once and preserve the original result binding.

A direct `join()` on an ordinary Future fails member selection with E0303.
A generic wait that resolves to the same invalid operation fails with
E0305. E0305 also explains a synchronous `.await` or a call used where
its completed output was expected. In the latter case the type checker
compares the expected type with the Future output only after unification
fails. The [diagnostic tests](../../tests/diagnostics.rs) verify the same
guidance for the CLI and editor. See the [verification record](../cycles/FUTURE_WAITS.md).

For `pending.await?`, the grammar excludes `await` from the field path of
the question operand. The parsed await consumes the Future before ordinary
error propagation examines its result.

## From syntax to a typed activation

1. A bare block in argument position becomes a deferred closure in the ordinary
   CST and AST. A zero-argument synchronous closure has two pipe delimiters,
   with one parse for both `|| {}` and `| | {}`. Statement blocks are unchanged.
2. Type analysis interns a concrete Future for the anonymous body. Its free
   variable symbols, in stable order, supply the input types. The body admits
   yield and await. Its declared or inferred output determines the type of the
   consuming wait. A nominal method named join keeps ordinary method resolution.
   Generic callers delay the wait equation until the operand is concrete.
3. Ownership lowering emits capture, open-capture and invocation operations.
   Join omits the suspension checkpoint. A bare block copies scalar captures
   at initialization and definitively acquires its other inputs. Its generated
   interface records forwarded captures. Local named Futures preserve their
   own contracts, including non-send inputs and outstanding restitution.
   An executable argument crossing a `retain send` boundary must own the
   stored acquisitions throughout its capture tree. A temporary hidden inside
   that tree is rejected even if the caller immediately waits. Both std launch
   adapters check the result's send status using an ordinary typed parameter.
   Babi's completion adapter forwards the awaited result without a frame source clause. The checker
   opens the consumed Future's input slots and applies its saved result contract.
   A job that returns an owned capture transfers that value to the waiter.
4. Memory planning matches the concrete signature including the input and result
   types. This keeps inference prototypes out of physical frame selection.
   An await operand and its output retain distinct state coordinates. A helper
   returning a consumed input Future's result forwards its original output
   reservation along the full invocation path. A local descriptor can end
   before its result. The surviving retainer supplies the caller binding.
5. The backend emits one static definition per specialized construction site.
   Its name includes the caller, definition and site. A named or anonymous body
   uses the same poll, take, drop and cancellation machinery. The std completion
   adapter waits for the already submitted job and checks the output type.
   Opening captures for a wait only exposes logical input slots. The physical
   frame callbacks perform cleanup. Scheduling a second caller cleanup would
   attempt to access a nested capture that has no separate caller binding.
   A unit result has no physical output slot. A non-unit take transfers the
   selected bounded binding without relocating the payload.

## Partial inputs across suspension

A generated Future uses the base input type in its identity. Its stored
capture can have a narrower type. The [layout lookup](../../compiler/src/memory/layout.rs)
matches the declaration, generic arguments and output, then compares each
ordered capture field with the corresponding concrete body parameter. Both
memory planning and backend lowering read this same layout. Comparing the
base type directly with the parameter would reject `Batch{bytes}` during
emission even though type resolution and ownership had already succeeded.

The [partial client](../../stdlib/tests/partial.crb) holds the selected
Vector through a yield. A write to the sibling succeeds. A competing write
to the selected Vector [fails validation](../../stdlib/tests/negative/partial_masked.crb).
After `.await`, indexing and removal use the original backing region.

## Choosing storage before construction

The [planner](../../compiler/src/memory/planner/executions.rs) uses resolved call inputs,
consuming waits, flow edges and existing physical roots. A wait must occur on
every continuation before leaving the scope or starting another occurrence.
The analysis grows a set of proven blocks from waits backwards. Unknown cycles
and cancellable paths keep independent storage. This intentionally conservative
analysis treats a retained send executable as potentially launched even by a
user-defined provider. It does not infer scheduling from package names.

Proven synchronous waits use the ordinary caller datastack. Otherwise the
planner marks the frame, result and captured storage and follows linked
requirements and incoming arguments. The backend emits independent virtual
datastack segments for those reservation roots. Segment capacity follows the
configured stack. Only checked accesses materialize pages. Inline fields,
views and components of one root share its segment. Output and attachment
bindings keep their own roots, bounds and alignment.

The creating scope and live executions each hold the physical segments they
need. An execution retains external component bindings and supplied attachments
before publication. Releasing the scope removes its hold. The last release
runs after typed cleanup and unpinning, then retires the reservation and closes
the segment. These holds affect storage reclamation only. They never create
a source owner, copy payloads or settle a restitution obligation.

## Provider integration in std

The [provider client](../../stdlib/tests/providers.crb) demonstrates the native
boundary inside unchecked code. Its queue handles yielding work. A production
provider also has to keep its queue alive through pending notifications and
synchronize access when workers can enqueue concurrently.

- `execution_of` reads the control binding from a validated Future address.
  `corbo_future_submit` installs the queue and enqueue operation on that
  execution. Rejection is fatal. Callbacks run outside the runtime lock.
- `CorboFutureDescriptor` carries a single pointer to the stable execution
  record. It is an internal, single-use queue entry. The runtime keeps the
  record alive through poll and cleanup. `corbo_future_name` reads the site's
  static name. `corbo_future_poll` dispatches directly through the definition.
- Take an entry out of the queue before polling it. Pending waits for a wake,
  Yield requests another turn and Ready finishes execution. A wake during
  polling is coalesced under the execution lock. Completion waiters register
  under that same lock. A separate revocable waker identity prevents a late
  notification from selecting a new occupant at a reused address.
- Ordinary thread creation bypasses provider queues. A consumed OS worker
  joins its thread. Scope exit also joins a live handle. Launch failure
  stops the program at submission. Application errors stay inside the result.

## Completion and process exit

A bound launch must finish before its handle releases its captures and
unused result. The launch operation registers this obligation independently
of physical frame placement. Both caller storage and dedicated segments
obey it. The scheduler wait loop permits a Babi poll worker to drive queued
work while waiting for a child. A custom provider must keep its own queue
making progress. An unstarted local Future still follows cancellation.

An explicit consuming wait delivers the result. Otherwise the generated
drop callback finalizes its active payload once, including an error payload.
[Stage 129](129-method-lifecycle.md) describes the compile-time cleanup
selection. A live handle in `main` waits during ordinary destruction.
There is no extra global drain after main returns. Embedders retain their
explicit runtime shutdown API.

## Verification

```sh
cargo test --lib execution_storage_requires_a_wait_on_every_path
cargo test --test backend asynchronous::
cargo test --test runtime
python3 stdlib/tests/run.py partial executor babi babi_input babi_block babi_error babi_branch babi_cleanup babi_required babi_exit providers scheduler thread thread_spawn thread_sync
python3 stdlib/tests/run.py async_file async_sync async_timer async_buffered async_tcp async_udp
```

The branch fixture exercises explicit and implicit completion. The exit
fixture checks both workers finish before main returns. The required fixture
checks capture and result destruction before the next statement and that
discarding a lazy Future does not execute its body. The native harness covers
a queued child on one worker, separate provider queues, late notifications,
fatal rejection and reclamation of independent segments after completion.
