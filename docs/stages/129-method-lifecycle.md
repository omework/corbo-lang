# Stage 129 — Method lifecycle

[Return contracts](../../specs/RETURN_CONTRACTS.md#consuming-methods-and-destruction)
defines the language rules. This change uses the ordinary compiler pipeline.

```corbo
struct Job {
    new() {}

    pub fn finish(self) i64: drops {
        return 42;
    }
}

fn main() i64 {
    let job = Job::new();
    return job.finish();
}
```

## Syntax and declaration typing

`method_properties` follows any result relationships. One colon introduces
one or two space-separated properties. Both orders are valid. The words
remain identifiers elsewhere. The CST and AST keep the property spans
apart from the result clauses and the expression-body colon. Symbol and
generic resolution visit the property component in the header scope.

The declaration pass saves two properties on `FunctionSignature`. Feature
matching checks both. A drops receiver needs a complete, definitive input.
A returned acquisition cannot depend on the receiver that is destroyed.
The explicit `clean` hook already belongs to finalization and cannot itself
declare these properties. Invalid declarations report E0417.

A type may have several consuming methods and one required method. Only
synchronous std methods and compiler-provided operations can require
completion. Package identity comes from the driver. Importing a std symbol
does not confer that privilege on an application type. There is no numeric
ordering syntax. The required method can order other work in its body.

## Ownership and execution flow

The consuming acquisition makes the caller's previous binding unavailable.
For synchronous calls the caller keeps the acquired slot alive, temporarily
passes it to the method body, then finalizes it immediately on return. This
also covers a different consuming method triggering a still outstanding
operation. Async consuming calls transfer the receiver to the lazy frame.

[Lifecycle preparation](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/ownership/analysis/lifecycle.rs) resolves
the operation using the concrete member scope and type arguments.

* With arguments, the caller provides every argument explicitly. After
  level checking, the compiler connects the saved guarded calls, input
  and output storage identities and destruction points. An operation on
  a different value or a later call cannot discharge an earlier obligation.
  Uncovered destruction reports E0416 with the method and parameter names.
  This check runs before ownership publication. A synthetic finalizer
  that verifies the structure of a type cannot create an obligation for
  a fictitious user value. The proof uses the actual destruction events.
* With no arguments, the ordinary cleanup graph gains a first block. It
  acquires the still-live receiver temporarily, calls the operation and
  finalizes the unused result. It then continues into the original clean
  body. A type without a clean body gets a unit exit identified by the
  property's AST node. Explicit calls still deliver their results. Triggering
  a consuming operation inside finalization never starts destruction again.

The normal dispatcher checks the generated calls. The planner sees ordinary
typed slots, call arguments, result storage, scope endings and attachments.
A temporary acquisition ending in restitution alone never cleans the value.

## Selecting the cleanup path

The compiler's [cleanup scheduler](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/backend/cleanup_plan.rs)
specializes the existing cleanup recipes using the actual return edge.
Each completed receiver selects the entry after the implicit operation.
Nested projections and temporary argument receipts preserve that selection.
A bound method carries the receiver projection through its descriptor.
At join or await the compiler maps the child’s completed inputs back through
the saved capture fields. Even a unit-returning helper can change its input's
cleanup recipe. Subsequent
writes inside the receiver preserve completion. Replacing the receiver
installs the new value's recipe. The emitter receives direct cleanup calls
and static continuations. There is no object flag or address comparison in
generated C++ for this decision.

## Spawned work

The current join handle is a generated completion Future. The std runtime
registers a launched execution when submitting it to the provider or OS
thread. Destruction waits for completion before releasing the unused result.
The separate result binding survives through an explicit wait. Local
unstarted Futures still cancel without running. The distinction depends
on actual scheduling, independently of datastack placement. See
[async execution](121-async-execution.md).

## Verification

```sh
cargo test --locked --test packages lifecycle::
cargo test --locked --test backend drops_finishes
cargo test --locked --test runtime
python3 stdlib/tests/run.py --compiler target/debug/corboc babi_required babi_cleanup babi_branch babi_exit providers thread_spawn
```

The native traces distinguish explicit result delivery from implicit
destruction, including the active Err payload. Tests cover two live values,
moves, replacement, early exits, generic receivers, bound methods, loops,
temporary captures, cancellation of an unstarted async consuming method,
use after a consuming call and malformed contracts. The runtime harness also checks
progress when the only poll worker waits for its own queued child.
