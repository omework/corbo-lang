# CPP-SCOPE-01 — Native scope boundaries

**Scope.** The compiler resolves a balanced native scope at each
`OpaqueEffect`. The native C++ API attaches to the invocation and can
own temporary Corbo reservations. The C ABI gains `corbo_stack_leave`
without changing any existing record or the behavior of strict reset.
Use the runtime built from the same revision as the compiler.

| Invariant | Executable evidence |
| --- | --- |
| The scope is planned once and executed on each visit | `native_scopes_use_the_planned_workspace_per_visit` inspects the memory plan and emitted guard, then runs the optimized loop three times. |
| A synchronous attachment does not start an executor, open a stack or commit pages | `native_scopes` attaches via an opaque context, checks two environments, an empty early return, nested typed cleanup counts and the initial cursor and commitment. |
| An asynchronous call uses the poll workspace and existing executor | `generated_future_callbacks_resume_yields_and_take_the_original_result_binding` checks native blocks on both sides of suspension and keeps the separate result binding. |
| Cleanup runs independently of page policy | `local_cleanup` checks nested destruction order, a live root inside both callbacks, an early return and zero live slots with pages still committed. |
| Only dead whole pages are returned | `physical_reclamation` covers recommit, live boundary bytes, protected floors, sparse gaps, repeated suffix reuse, out-of-order release and threshold changes. The C ABI test switches policy on an existing stack. |
| Source clients use the same workspace | `native_local_cleanup_precedes_reclamation_on_the_current_workspace` verifies two finalizer effects, cursor restoration and commitment before shutdown in both build profiles. |
| The item owns its region until removal | `surviving_item_region` exercises retired intervals above and below a surviving child across two nested scopes. It checks slot identity, byte contents, live reservations, occupied bytes and suffix reclamation. |
| Copying survives mutation and destruction of the source | `native_scope_preserves_copied_string_in_older_vector` builds a Corbo client against std. C++ copies three bytes, zeroes the source and exits. A second block uses fresh storage. Corbo verifies the String length, bytes and 1 KiB region override and removes the item. |
| Attachments share the live descriptor | `native_vector_shares_the_live_descriptor_and_cleans_local_storage` exercises two region sizes, scalar loads and stores, append from local storage and Corbo reuse. |
| Exactly one finalizer runs for each item | `vector_adapter_constructs_inline_items_for_corbo_cleanup` checks output `ACB` across C++ removal, local owner destruction and Corbo removal. |
| Invalid nesting cannot close another scope | Isolated fatal tests cover foreign and out-of-order native marks. Existing strict reset, pinned storage, bounds and order tests remain in force. |

## Reproduction

```sh
cargo test --locked --test runtime
cargo test --locked --test backend -- native_scopes_use native_local_cleanup generated_future_callbacks
cargo test --locked --test packages -- native_scope native_vector vector_adapter
python3 scripts/stdlib_docs.py --check
```

Run the [runtime CMake checks](../../stdlib/native/runtime/README.md)
to exercise the C header and C++ runtime together. The [stage guide](../stages/131-native-scopes.md)
contains examples for both sides.

## Reclamation check

A standalone C++17 client used the installed headers and archive on
macOS arm64 with exceptions disabled. It created two nested 2 MiB locals,
wrote their full payloads and checked the bytes again in each finalizer.
Each column below samples the same workspace before shutdown.

| Live locals | Finalizers so far | Cursor | Immediate committed | 4 MiB threshold committed |
| --- | ---: | ---: | ---: | ---: |
| Both | 0 | 4 MiB | 4 MiB | 4 MiB |
| Outer only | 1 | 2 MiB | 2 MiB | 4 MiB |
| Neither | 2 | 0 | 0 | 0 |

These are runtime commitment counters. The test does not measure RSS.
The automated native tests use the machine's page size and exercise
sparse backing and guard pages as well. The reclamation change passed
204 backend tests, three runtime integration tests, the stored String
client, both CTest targets and the native suite under UBSan on macOS
arm64. The installed C++17 attachment and cleanup examples also ran.

## Earlier evidence and limits

The earlier attachment run on macOS arm64 used `cargo test --locked --no-fail-fast -- --test-threads=6` and
passed all 2,182 tests with zero failures or ignored tests, including
203 backend tests and 133 package tests. Both CTest targets passed. A standalone C++17 client
compiled with exceptions disabled against the CMake-installed archive and
headers and executed successfully. Both stage guide examples compiled
and ran. The native runtime suite passed under UndefinedBehaviorSanitizer.
AddressSanitizer stalled at initialization before any test output. An
independent hello-world executable stalled at the same point, so no
AddressSanitizer result is claimed.

The numeric model comparison covers established allocator operations.
The native leave operation was tested directly. No new reference model,
mutation testing, proof of arbitrary C++ behavior or execution on other
platforms is claimed. The String fixture now uses the public [Vector adapter](../stages/131-native-scopes.md#vectors). The compiler does not generate public C++ wrappers
for arbitrary Corbo types.
