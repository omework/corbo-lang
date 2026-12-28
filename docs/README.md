# Corbo documentation

[Français](README-fr.md) · [Run the first example](../README.md) · [Library guide](../stdlib/README.md) · [Source index](STDLIB.md)

Start with [the batch example](../examples/current/src/main.crb). It shows a partial
parameter, a bounded collection and a pending operation in one short program.
[The current model](CURRENT_MODEL.md) explains the rules behind those lines.

For compiler internals, start with the [stage index](stages/README.md).
The [result contracts](../specs/RETURN_CONTRACTS.md) and
[method lifecycle](stages/129-method-lifecycle.md) explain the signatures
used by this edition. See [the design article](../articles/FROM_RUST_TO_CORBO.md)
for the reasoning behind temporary acquisition.

## Choose a guide

| Task | Guide | Source or test |
| --- | --- | --- |
| Highlight Corbo in VS Code | [Installation and Corbo Night](../ide/vscode/README.md) | [Syntax tests](../ide/vscode/test/highlighting.test.cjs) |
| Build a file or package with this library | [Compiler setup](COMPILER_REPOSITORY.md) | [Package manifest](../examples/current/package.toml) |
| Grow storage, reuse a slot or look up a key | [Collections](COLLECTIONS_API.md) · [Hash maps](HASH_MAP.md) | [Pool](../stdlib/tests/pool.crb) |
| Process a sequence | [Iterators](ITERATORS.md) | [Map](../stdlib/tests/iter_map.crb) |
| Select text without copying bytes | [UTF-8](UTF8_STRINGS.md) | [String ranges](../stdlib/tests/string_range.crb) |
| Propagate an error or handle EOF | [Result and Option](RESULTS.md) | [HTTP outcomes](../stdlib/tests/http_outcomes.crb) |
| Read or buffer a file | [File I/O](FILE.md) | [File client](../stdlib/tests/public_file.crb) |
| Use a socket or parse HTTP | [Networking](NETWORKING.md) · [HTTP](HTTP.md) | [Duplex TCP](../stdlib/tests/tcp_split.crb) |
| Schedule work or synchronize threads | [Async and threads](ASYNC_API.md) · [Channels](CHANNELS.md) | [Providers](../stdlib/tests/providers.crb) |
| Encode bytes, measure time or process arguments | [Binary and time](BINARY_AND_TIME_API.md) · [Arguments](ARGUMENTS.md) | [Process](../stdlib/tests/process.crb) |
| Stream compressed data | [Compression](COMPRESSION.md) | [Gzip](../stdlib/tests/gzip_stream.crb) |
| Find crypto and certificate modules | [Crypto and TLS](CRYPTO.md) | [TLS adapter](../stdlib/src/net/tls/openssl) |
| Inspect native support | [ABI source index](RUNTIME.md) · [Memory metrics](RUNTIME_METRICS.md) | [Runtime](../stdlib/native/runtime/README.md) |
| Reproduce checks | [Verification matrix](VERIFICATION_MATRIX.md) · [Documenting changes](DOCUMENTING.md) | [Cycle report](cycles/STDLIB_62558B6.md) |

## Editions

This index covers the `corboc-rs` edition of the library. The
[migration ledger](../stdlib/MIGRATION.md) maps the previous 107 files to
the current APIs. See [the implementation checklist](IMPLEMENTATION_CHECKLIST.md)
for the scope of the import.

The repository also preserves earlier language and compiler work. The root
`CORE_GRAMMAR.ebnf`, `rust_frontend/`, `prototype/`, `runtime/`, older design
notes, validation campaigns and `examples/features/` describe earlier revisions.
In particular, examples with `&mut`, `impl`, `->` or `E.Variant` use the older
syntax. Follow the links above for current examples. Historical benchmark and
audit results only apply to the revisions that produced them.
