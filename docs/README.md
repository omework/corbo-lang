# Corbo documentation

[Français](README-fr.md) · [Run the first example](../README.md) · [Library guide](../stdlib/README.md) · [Source index](STDLIB.md)

Start with [How Corbo works](../specs/RULES.md). It follows a value through
a call, explains the seven rules and shows how to read ownership contracts.
In the [batch example](../examples/ownership/batch/src/main.crb), the Future
acquires only `values`. The caller can still update `bias`. Awaiting `fill`
restores the vector. The synchronous entry point joins the Babi task.

For compiler internals, start with the [stage index](stages/README.md).
The [result contracts](../specs/RETURN_CONTRACTS.md) and
[method lifecycle](stages/129-method-lifecycle.md) explain the signatures
used by this edition. See [the design article](../articles/FROM_RUST_TO_CORBO.md)
for the reasoning behind temporary acquisition.

## Choose a guide

| Task | Guide | Source or test |
| --- | --- | --- |
| Highlight Corbo in VS Code | [Installation and Corbo Night](../ide/vscode/README.md) | [Syntax tests](../ide/vscode/test/highlighting.test.cjs) |
| Build a file or package with this library | [Compiler setup](COMPILER_REPOSITORY.md) | [Package manifest](../examples/ownership/batch/package.toml) |
| Grow storage, reuse a slot or look up a key | [Collections](guides/COLLECTIONS_API.md) · [Hash maps](guides/HASH_MAP.md) | [Pool](../stdlib/tests/pool.crb) |
| Process a sequence | [Iterators](guides/ITERATORS.md) | [Map](../stdlib/tests/iter_map.crb) |
| Select text without copying bytes | [UTF-8](guides/UTF8_STRINGS.md) | [String ranges](../stdlib/tests/string_range.crb) |
| Propagate an error or handle EOF | [Result and Option](guides/RESULTS.md) | [HTTP outcomes](../stdlib/tests/http_outcomes.crb) |
| Read or buffer a file | [File I/O](guides/FILE.md) | [File client](../stdlib/tests/public_file.crb) |
| Use a socket or parse HTTP | [Networking](guides/NETWORKING.md) · [HTTP](guides/HTTP.md) | [Duplex TCP](../stdlib/tests/tcp_split.crb) |
| Schedule work or synchronize threads | [Async and threads](guides/ASYNC_API.md) · [Channels](guides/CHANNELS.md) | [Providers](../stdlib/tests/providers.crb) |
| Encode bytes, measure time or process arguments | [Binary and time](guides/BINARY_AND_TIME_API.md) · [Arguments](guides/ARGUMENTS.md) | [Process](../stdlib/tests/process.crb) |
| Stream compressed data | [Compression](guides/COMPRESSION.md) | [Gzip](../stdlib/tests/gzip_stream.crb) |
| Find crypto and certificate modules | [Crypto and TLS](guides/CRYPTO.md) | [TLS adapter](../stdlib/src/net/tls/openssl) |
| Inspect native support | [ABI source index](RUNTIME.md) · [Memory metrics](guides/RUNTIME_METRICS.md) | [Runtime](../stdlib/native/runtime/README.md) |
| Reproduce checks | [Verification matrix](VERIFICATION_MATRIX.md) · [Documenting changes](DOCUMENTING.md) | [Cycle report](cycles/CONSOLIDATION.md) |

## Current and historical material

The [compiler](../compiler/README.md) and [runtime](../stdlib/native/runtime)
build from this tree. The [migration ledger](../stdlib/MIGRATION.md) maps the
107 original library files to the current APIs. See [the checklist](IMPLEMENTATION_CHECKLIST.md)
and [verification matrix](VERIFICATION_MATRIX.md) for the latest results.

The [pre-consolidation tag](https://github.com/omework/corbo-lang/tree/pre-consolidation)
retains the earlier prototype, frontend, runtime, grammar, reference-based examples,
validation campaigns and reports. Their results apply to the revisions they tested.
