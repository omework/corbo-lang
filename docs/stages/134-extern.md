# 134 — Calling synchronous Corbo code from a C++ host

[Interop contract](../../specs/CPP_INTEROP.md#explicit-synchronous-exports) ·
[Runtime startup](133-shared-runtime.md) · [Independent storage](132-independent-storage.md)

## A complete call

Save this as `bridge.crb`. A library needs no `main`. `pub` alone keeps
`step` accessible to Corbo code without adding a C++ entry.

```corbo
pub fn step(n: i64) {
    n += 1;
}

extern pub fn increment(n: i64) {
    step(n);
}

extern pub fn inspect(n: read i64) Address<i64> from n {
    unchecked {
        return addrof(n);
    }
}
```

Save the host as `host.cpp`. The scalar is initialized once on an independent
datastack. The two calls use the same allocation. End access through the
view before freeing it.

```cpp
#include "bridge.hpp"
#include <cassert>

int main() {
    corbo::runtime.boot();
    const auto n = corbo::runtime.allocate<int64_t>(41);
    bridge::increment(n);
    {
        const auto view = bridge::inspect(n);
        assert(view.load() == 42);
    }
    const bool freed = corbo::free(n);
    corbo::runtime.shutdown();
    return freed ? 0 : 1;
}
```

```sh
corboc build --lib bridge.crb
c++ -std=c++17 -pthread -Ibuild/include host.cpp build/libbridge.a -o host
./host
```

For a package, use `corboc build --lib .`. The namespace and header use
the package name or the file stem. `-o path/libcustom.a` relocates the
archive and its adjacent `include/` directory without changing the namespace.
Each archive includes the native runtime objects. Use one linked runtime.
Supply any external libraries required by selected CMake dependencies at
the final host link. A release profile also needs a compatible LTO toolchain.

## Signatures and access

| Corbo declaration | C++ entry |
| --- | --- |
| `extern pub fn increment(n: i64)` | `bridge::increment(n)` takes a const `StaticAddress<int64_t>` key |
| `extern pub fn increment(self)` on `Counter` | `bridge::Counter::increment(counter)` takes the receiver key first |
| `Address<i64> from self.count` | A read-only view over the selected field, valid only during the agreed access |
| `StaticAddress<i64>` | The independent key survives call cleanup. Its recipient takes responsibility for explicit release. |

A plain C++ scalar, pointer, local `runtime.create` result or scoped
`Address<T>` cannot be passed as a key. `runtime.allocate<T>` handles the
runtime's fixed-width integers, floats and bool. A nominal tag identifies a
compiled struct or enum. It has no C++ payload layout. Constructing a tag
does not initialize a Corbo object. Native producers must use an existing
independent allocation with the exact Corbo ABI and cleanup for that type.

This first interface supports concrete synchronous functions and methods
in the entry module, ordinary whole `send` inputs and read contracts.
A consuming or partial formal needs a different handoff and is rejected.
Procedures have no payload. Plain value returns, generic export templates
and async declarations are rejected. The native type mapping currently
covers scalars and non-generic structs and enums. Unsupported mappings
fail before native publication. There is no runtime ownership checker.
A C++ caller must serialize use with free, honor read and exclusivity,
and keep the original allocation alive for every use of a view.

## Returning an existing independent key

A host can supply an independent record that already contains a key.
This example forwards that identity. Releasing the record afterwards cannot
invalidate the target because both allocations have independent lifetimes.

```corbo
pub struct Envelope {
    key: StaticAddress<i64>;

    extern pub fn take(self) StaticAddress<i64> from self {
        unchecked {
            return self.key;
        }
    }
}
```

The C++ caller obtains the key with `bridge::Envelope::take(packet)`.
The source clause identifies the input carrying the descriptor. Copying
its two words leaves the target in place. The caller takes responsibility
for ending access and freeing the target. An earlier copy of the key
cannot free a new occupant of a reused slot.

## Creating an object in Corbo for a C++ caller

A factory can build a value directly in independent storage. To add this
factory to the example above, put the import at the top of `bridge.crb`.

```corbo
use std::WeakHandler;

extern pub fn number() StaticAddress<i64> {
    let h = WeakHandler<i64>::new(42);
    unchecked {
        return h.into_static();
    }
}
```

The method consumes `h`. Calling `h.free()` or handing off `h` again fails
ownership validation. A temporary acquisition through `*h` must end first.
A temporary holder such as `let temp := h;` also cannot give away a
handler that it owes back. The object stays at its original address after
the factory returns.

With the runtime running, the C++ host can pass the returned key directly
to the other functions in the example.

```cpp
const auto key = bridge::number();
bridge::increment(key);
{
    const auto view = bridge::inspect(key);
    assert(view.load() == 43);
}
const bool released = corbo::free(key);
assert(released);
```

The key carries the existing slot and generation. Its C++ destructor does
nothing to the target. Arrange one explicit release after the last access.
Only the first successful release runs the target's cleanup. A stale key
cannot release a later occupant of the slot.

## Compiler path

1. Grammar and CST preserve `EXTERN` independently of `PUB` and `ASYNC`.
   Both AST header kinds retain it. Declaration resolution saves the flag,
   validates the public signature and treats a returned address as scoped.
   The send pass checks actual stored types even with no Corbo caller.
2. A directly returned `addrof` follows the same scope forwarding rule as
   other direct results. The owner stack carries the acquisition. An empty
   component path identifies a standalone address for the same guarded
   source check used on address fields. Locally stored addresses keep their
   lexical limit. A wrong source fails result conformance.
3. Memory planning and constant evaluation run normally. Library lowering
   seeds the shared callable queue with explicit exports. The executable IR
   stores the selected function index, formal order, C++ tags and target layout.
   Generated definitions and the public header use a single declaration emitter.
4. The wrapper resolves each key, enters the active workspace, reserves the
   result and attachments, then uses the compiled invocation adapter. It
   reads the returned binding or key before releasing scratch reservations.
   Invalid generations fail before entering the function. There is no
   cross-language restitution call, per-object tracking or hidden payload copy.

## Verification

Run `cargo test --locked --lib explicit_native_linkage` and
`cargo test --locked --test packages extern_bindings`. The native hosts
exercise ordinary arguments, conditional address selection, field access,
key transfer, stale generations, repeated calls, workspace balance and
a CMake header dependency. The negative cases check declaration errors,
scope escape, live masking, source mismatch and non-send inputs.

`cargo test --locked --test packages into_static` checks consumption and
unchecked access. Its native host compares the payload address recorded
before handoff with the address returned by the exported method, observes
cleanup at explicit release and checks stale keys after another allocation.
