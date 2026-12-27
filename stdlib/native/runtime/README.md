# Minimal native runtime

A standalone C++17 static library with a C ABI for the compiler's saved memory
and async contracts. It allocates real virtual memory; `CursorModel` remains its
numeric reference. Pool and `A<T>` are std types and have no native special case.

```sh
cmake -S stdlib/native/runtime -B build/std-native -DCMAKE_BUILD_TYPE=Release
cmake --build build/std-native
ctest --test-dir build/std-native --output-on-failure
```

Include `corbo/runtime.h` and link `corbo_runtime` plus the platform thread/C++
libraries. CMake propagates the required linkage. ABI version is currently **5**;
the historical runtime under the repository root has a different ABI. Public runtime records
are opaque capabilities and callback metadata, not language object layouts.

In the matching compiler checkout, `cargo test` also compiles and executes the native tests on Unix (requires a
C++17 compiler; `CXX` selects its executable). CMake additionally checks a genuine
C caller. Explicit `SDKROOT` is honored on macOS. If an installed Apple linker
cannot read a newer default SDK's TAPI format, the Rust harness can select a
compatible installed SDK without modifying system configuration. For CMake,
select it explicitly with `-DCMAKE_OSX_SYSROOT=/path/to/MacOSX.sdk` if needed.

See [Stage 52](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/docs/stages/52-native-runtime.md) for lifetimes, memory backing,
async configuration, scheduler replacement, platform evidence and integration
boundaries. [Stage 53](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/docs/stages/53-scalar-backend.md) emits synchronous
scalar programs. [Stage 61](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/docs/stages/61-backend-completion.md) emits async
creation, poll/resume, await and typed cleanup callbacks through the same pipeline.
Native fixtures, local Future waits and [Babi](../../src/babi/launch.crb)
drive generated callbacks. [Stage 121](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/docs/stages/121-async-execution.md)
describes the single-use scheduling descriptor, revocable wake identities,
independent datastack holds and typed cleanup. Providers own their queues
and call `corbo_future_poll` after removing a ready descriptor. Dedicated
OS threads bypass those queues.

The native C ABI is non-throwing in C++. Allocating/runtime operations retain
internal exception handlers and convert uncaught native failures to fatal
runtime diagnostics before they can unwind into generated code.
`corbo_address_pointer` resolves a live bounded virtual span to a non-null
pointer independently of backing; it never commits pages. Only actual checked
access requests backing for its span. See
[backend contracts](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/docs/stages/55-backend-optimizations.md).

Runtime ABI 5 passes the half-open byte bounds and alignment directly in
`CorboAddress`. A whole reservation carries the cursor offsets needed for
release. Each caller keeps the enclosing boundary in its `CorboMark`.
There is no registration of ordinary slots, views or scopes. Explicit links,
pins, growth authority, deferred dead intervals and page state remain sparse.
Checked code relies on compiler-proved lifetimes. Unchecked callers must
discard addresses at release even if the same bytes are immediately reused.
Rebuild all native consumers for the new record sizes.

[ABI 4](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/docs/stages/56-composite-backend.md) removes the extra address
word from ordinary components. Rebuild generated C++ and the runtime together.
`corbo_cell_get` and `corbo_cell_set` use the existing bounded operand table for
exceptions to direct inline storage. The table also carries temporary disposition.
Only actual address descriptors export words. Binding and clearing an inline
position leave its payload bytes and page commitment untouched.

The backend completion work also registers immutable program-lifetime spans via
`corbo_address_static`. Their bounded views use the same liveness, alignment and
derivation checks. `corbo_address_read` permits reading such storage; mutable
access rejects. Static spans consume neither datastack cursor capacity nor page
commitment. Their backing must remain valid for the program's lifetime.

Component bindings carry their source stack and bounded capability as native
metadata. This permits a descriptor in one workspace to designate validated
storage in another without making arbitrary foreign capabilities importable.
Disposition bits transport saved definitive/temporary facts. Clear/release removes
the corresponding metadata; these operations do not perform language cleanup
or extend a source stack's lifetime. See the
[completion ledger](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/docs/stages/61-backend-completion.md).

ABI 3 adds CorboPositionBinding: initialized current bounds and optional original
growth authority in compiler-managed native metadata. Empty initialization keeps
the full usable reservation separately from its zero-length current view. Range
bindings have no growth limit. Prepare checks the adjacent span without touching
payload; commit publishes after caller-proved construction and rejects stale,
foreign, nonadjacent or excessive spans. Ordinary rebind/clear/release removes
growth authority. The source sequence descriptor remains two words. These
resources do not infer ownership or extend lifetimes. See
[Stage 72](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/docs/stages/72-native-growing-bounds.md) for native/source tests
and [Stage 114](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/docs/stages/114-storage-providers.md) for executable append.

ABI 2 makes `corbo_task_take`, `join` and `block_on` return a
`CorboTaskResult` bounded binding. Its output record is native metadata, not a
caller-supplied language value destination. Generated take callbacks transfer the
already constructed result binding. They never relocate its payload. The saved
memory plan retains/releases the result's reservations independently of the
consumed frame and closed task workspace. Unit returns an empty binding. Failure
leaves that record empty. A binding into the soon-closed task workspace or a frame
that the runtime releases is rejected. Stored obligations remain a responsibility
of the generated typed plans, not of this opaque native record.

Native tests verify frame destruction followed by result access, stable result
bounds across scratch reservations and runtime shutdown, and explicit later result
release. These kernel tests do not claim async source emission is complete.

The caller reserves result storage before invocation or future creation. The
output payload is separate from the future state: only its compiler binding is
stored there. Taking a result selects existing storage, without a partial
definitive move from the future or a replacement buffer supplied by an executor.
ABI 2 also preserves existing immediate operands and root disposition in native
metadata. **The whole constant model remains provisional and to be challenged.**

Component cells also preserve immediate immutable operands using `CorboOperand`,
the same bounded-or-immediate native record used by task results.
`CorboTaskResult` is an alias for the current native operand record. Constants have no
ownership address, definitive disposition or payload reservation. Ordinary
bindings retain their exact source capability; replacement/clear/release removes
old metadata. See [Stage 62](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/docs/stages/62-backend-execution-gaps.md).
The whole constant model remains **provisional and to be challenged**.

## Standard library integration

[Stage 115](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/docs/stages/115-stdlib-completion.md) documents the
current executor, synchronization and sequence clients. The runtime exposes
the following additions to ABI 5.

- `corbo_memory_stats()` samples process-wide virtual capacity, committed
  pages and occupied bytes independently. For a growing region the contribution
  to occupied is the published prefix. Untouched capacity and guards add zero.
- `corbo_reserve_item_region` attaches a separate bounded reservation to a
  prepared parent slot. The original backing lease owns the child list.
  `corbo_position_shrink` retires the suffix after generated finalization.
  It clears exactly the removed slots' metadata before any subsequent reuse.
  Normal scalar items add no per-item runtime record.
- `corbo_offload_next` requests blocking dispatch for the next fresh send
  child. Completion wakes its registered parent. Dropping the child waits for
  its last poll before releasing caller-owned storage. Completed default
  blocking workers are joined during subsequent dispatch or shutdown.
- The C++ header `corbo/sync.hpp` implements the synchronization resources
  shared by explicit std endpoints. They do not change Corbo object layout.
  The C ABI remains available through `corbo/runtime.h` alone.
