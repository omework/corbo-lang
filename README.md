# Corbo

[Français](README-fr.md) · [Standard library](stdlib/README.md) · [Source reference](docs/STDLIB.md) · [Guides](docs/README.md)

Corbo is an experimental systems language. Its starting point is that a programmer
can tell the compiler which part of a value an operation needs, who may use it
and when it must come back. Corbo calls this the **Zero Ref** model. Checked
code works with owned values and temporary acquisitions. Address manipulation
belongs inside `unchecked`.

This repository contains the [standard library](stdlib/src), its
[native runtime](stdlib/native/runtime) and [executable examples](stdlib/tests).
The matching compiler is [corboc-rs](https://github.com/omework/corboc-rs/tree/45b3684801b8558a8dec37d77bf64a443848b780).
The earlier compiler and runtime in this tree are historical.

## A field at a time

A batch has a vector and a number to add to its first element. While a Future
holds the vector, the caller can still change the number.

```corbo
use std::Vector;

#(datastack:region_size=1K)
struct Batch {
    values: Vector<i64>;
    bias: i64;

    new() {
        self.values = Vector<i64>::new();
        self.bias = 0;
    }
}

async fn fill(batch: Batch{values}) {
    yield;
    batch.values.push(40);
}

fn main() i64 {
    let batch = Batch::new();
    let pending = fill(batch);
    batch.bias = 2;
    pending.join();
    return batch.values[0] + batch.bias;
}
```

`Batch{values}` selects just the vector. Creating `pending` makes that field
unavailable immediately. The assignment to `bias` is legal because it touches
a different field. Joining drives the Future to completion and restores access
to `values`. The program returns **42**.

Try moving the final read above `pending.join()`. The compiler rejects the
overlap. The [negative client](stdlib/tests/negative/partial_masked.crb)
exercises the same check with a second write.

## Build and run

Use a recent stable Rust toolchain, Cargo and a C++17 toolchain. Place
`corboc-rs` beside `corbo-lang`. See the [compiler setup](docs/COMPILER_REPOSITORY.md)
for the tested revision and alternative locations. From this repository's root,
build the [example package](examples/current/src/main.crb).

```sh
cargo build --manifest-path ../corboc-rs/Cargo.toml --release --locked
compiler=../corboc-rs/target/release/corboc-rs
mkdir -p build
"$compiler" check examples/current --stdlib-dir stdlib/src
"$compiler" build examples/current --stdlib-dir stdlib/src -o build/batch
./build/batch
echo $?
```

The program sets its exit status and produces no console output. The last
command prints `42`. The explicit `--stdlib-dir` makes the compiler consume
the sources you are editing here. For a single file, try the [Vector client](stdlib/tests/vector.crb).

```sh
"$compiler" check stdlib/tests/vector.crb --stdlib-dir stdlib/src
"$compiler" check examples/current --stdlib-dir stdlib/src --watch
```

## What to explore

| Question | Guide | Running example |
| --- | --- | --- |
| Where does a growing collection store its data? | [Regions and construction](docs/COLLECTIONS_API.md) | [Vector cleanup](stdlib/tests/vector_cleanup.crb) |
| Can a substring share the original bytes? | [String ranges](docs/UTF8_STRINGS.md) | [Nested bounds](stdlib/tests/string_range.crb) |
| How can a stream be used again after buffering? | [Scoped handles and files](docs/FILE.md) | [Buffered file](stdlib/tests/buffered_file.crb) |
| How can a read and a write be pending together? | [Networking](docs/NETWORKING.md) | [TCP split](stdlib/tests/tcp_split.crb) |
| How do I schedule a Future or run a dedicated thread? | [Babi and threads](docs/ASYNC_API.md) | [Babi](stdlib/tests/babi.crb) |
| How do I return a recoverable failure? | [Results and propagation](docs/RESULTS.md) | [Timer](stdlib/tests/async_timer.crb) |

## Working on std

```sh
python3 stdlib/tests/run.py --compiler "$compiler" vector partial string_range babi
python3 scripts/stdlib_docs.py --check
```

See [verification](docs/VERIFICATION_MATRIX.md) for what ran on each platform
and [the migration ledger](stdlib/MIGRATION.md) for changed APIs. The
[current guide index](docs/README.md) distinguishes this edition from the
earlier reference-based examples and compiler research preserved in this tree.

## Licensing

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE). The library carries
[third-party notices](stdlib/THIRD_PARTY_NOTICES.txt).
