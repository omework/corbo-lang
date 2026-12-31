# 133 — Shared C++ runtime startup

[Interop specification](../../specs/CPP_INTEROP.md#shared-startup) · [Native scopes](131-native-scopes.md) · [Task execution](121-async-execution.md)

A host and a Corbo function need the same live environment. Opening two stacks
with identical capacities gives them different cursors. Linking two copies of
the runtime also gives them different registries for independent allocations.
The [boot API](../../stdlib/native/runtime/include/corbo/boot.hpp) connects both
callers to the [same compiled state](../../stdlib/native/runtime/src/boot.cpp).

## C++ as startup owner

```cpp
#include <corbo/boot.hpp>
#include <corbo/vector.hpp>
#include <cstdlib>

int main() {
    CorboRuntimeConfig config{CORBO_RUNTIME_ABI_VERSION, 2, 1 << 20};
    corbo::runtime.boot(config, 4096);
    {
        auto n = corbo::runtime.create<int64_t>(40);
        auto items = corbo::runtime.create<corbo::Vector<int64_t>>();
        items.push(n.load() + 2);
        if (items.index(0).load() != 42) std::abort();
    }
    corbo::runtime.shutdown();
}
```

The example configures two workers, a 1 MiB datastack capacity and a 4096-byte
default region. It performs only synchronous operations, so it starts no executor.
The optional second boot argument is a byte count. Zero leaves the region
unset. Supply an explicit byte count to the vector constructor in that case.

Scalar creation constructs a local in the selected workspace. Its load and
store operations use the same representation as scalar vector elements.
The supported C++ types are the fixed-width integers through 64 bits, float,
double and bool. A value's binding identifies its actual stack even after a
nested call changes the current workspace. The braces end the C++ locals
before shutdown. Independent `!auto` targets still require explicit release.

## Corbo as startup owner

The frontend and validation rules are unchanged. [RuntimeConfig](../../compiler/src/runtime.rs)
reads the entry module's saved datastack capacity and default region size.
The [emitter](../../compiler/src/backend/cpp.rs) generates one boot call in
`main`, passes the startup workspace to `corbo_entry`, and shuts down after
the result is read. An outstanding execution at standalone program exit keeps
the existing process termination behavior.

Defining `CORBO_NO_MAIN` suppresses that bootstrap. A C++ host boots once,
calls `corbo_entry(CorboStack*)` with a live workspace as often as needed,
then shuts down. Each call runs the program entry function. Its return is
the existing full scalar bits. The host can keep a different stack active
outside the call. Use [synchronous exports](134-extern.md) to call individual functions or methods.

## Workspaces and cleanup

| Operation | Selection and lifetime |
| --- | --- |
| Boot | The startup thread opens the primary stack. An incompatible ABI or any second boot is fatal. |
| First use on a foreign thread | Open a thread-local stack at the configured capacity. The thread releases it at exit. Join host threads before shutdown. |
| Program entry and native blocks | Select the supplied workspace and effective region policy. Restore the previous selection on return, including nested calls. The native scope guard still releases temporary storage after local destructors. |
| Executor request | The first request opens the shared executor. Concurrent callers receive the same instance. Scheduler selection remains with the provider. |
| Poll, take and drop | Select the task workspace for that callback on whichever thread runs it. An unstarted drop uses the frame stack when no workspace exists. Restore the interrupted context before releasing task storage. |
| Explicit shutdown | The startup owner closes entry to new work, drains runtime-managed executions and their cleanup, joins workers, and closes the primary stack. An attempt to restart is fatal. |

`corbo::runtime.current()` returns a snapshot of the active attachment.
Reacquire it after switching workspaces or initializing the executor. A
native block's local `runtime` is the same kind of snapshot. The singleton
adds no ownership validation. Native code must finish its local values,
consuming task handles and callbacks before shutdown, synchronize shared
payloads, and keep code loaded until cleanup completes. A live handle cannot
be implicitly consumed by the host. A shutdown request on a foreign thread,
inside an activation or while foreign stacks are still attached is fatal.

## Linking and testing

The driver embeds the boot header and implementation in both direct and
CMake builds. For one executable the SDK defaults to static linkage. For a
host with dynamic modules, use a single shared library and link every
participant against it. Bundling a private static archive in each module
creates independent instances.

```sh
cmake -S stdlib/native/runtime -B build/runtime-shared -DBUILD_SHARED_LIBS=ON
cmake --build build/runtime-shared
ctest --test-dir build/runtime-shared --output-on-failure
cargo test --locked --test runtime
cargo test --locked --test backend native::
```

The shared-library test compares instance, configuration, executor and stack
identity across a [host](../../stdlib/native/runtime/tests/host.cpp) and a
[peer library](../../stdlib/native/runtime/tests/peer.cpp). The peer also
resolves the host's static identity. Native tests exercise concurrent first
use, release at thread exit, nested selections and draining shutdown.
[Backend fixtures](../../tests/support/backend_native.rs) compile real Corbo
and exercise standalone startup and repeated host calls.
