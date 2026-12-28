# Corbo

[Français](README-fr.md) · [Standard library](stdlib/README.md) · [Source reference](docs/STDLIB.md) · [Specifications](specs/) · [Guides](docs/README.md)

Corbo is an experimental systems language. Its starting point is that a programmer
can tell the compiler which part of a value an operation needs, who may use it
and when it must come back. Corbo calls this the **Zero Ref** model. Checked
code works with owned values and temporary acquisitions. Address manipulation
belongs inside `unchecked`.

This repository contains the [standard library](stdlib/src), its
[native runtime](stdlib/native/runtime) and [executable examples](stdlib/tests).
The matching compiler is [corboc-rs](https://github.com/omework/corboc-rs/tree/62558b660c63aaef123fec9e203a3e006c618ebd).
The earlier compiler and runtime in this tree are historical.

[Run the first example](#build-and-run) · [Bound a vector](#bound-a-vector) · [Slice text](#slice-text) · [Schedule two tasks](#schedule-two-tasks)

All four programs are Corbo. The snippets use Rust highlighting on GitHub.
For syntax highlighting and automatic language server setup, see the
[IntelliJ IDEA and RustRover plugin](ide/intellij/README.md) or the
[VS Code extension](ide/vscode/README.md). Compiler services require a version
of `corboc` with `lsp` support.

## A field at a time

A batch has a vector and a number to add to its first element. While a Future
holds the vector, the caller can still change the number.

```rust
use std::Vector;

#(datastack: region_size = 1K)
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
compiler=../corboc-rs/target/release/corboc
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

## Bound a vector

The [vector example](examples/readme/budget/main.crb) reserves a 1 KiB region
for the elements. The vector starts empty. Each `push` initializes one more
integer in that region.

```rust
use std::Vector;

#(datastack: region_size = 1K)
fn main() i64 {
    let numbers = Vector<i64>::new();
    let next: i64 = 10;

    while next <= 14 {
        numbers.push(next);
        next += 2;
    }

    return numbers[0] + numbers[1] + numbers[2];
}
```

The three values are `10`, `12` and `14`. The program returns their sum, **36**.

## Slice text

In the [text example](examples/readme/range/main.crb), `é` occupies two UTF-8
bytes. The range starts at byte 3 and stops just before byte 5.

```rust
use std::String;

#(datastack: region_size = 1K)
fn main() i64 {
    let text = String::new();
    text.push_str("café");

    {
        let accent := text[3..5];
        if accent.len() != 2 {
            return 1;
        }
    }

    text.push_str("!");
    if text.len() != 6 {
        return 2;
    }

    return 0;
}
```

`accent` uses the bytes in `text` without copying them. The inner block ends
the acquisition, so `text` can grow again. Appending `!` brings the length
to six bytes. The program returns **0** when both length checks pass.

## Schedule two tasks

The [Babi example](examples/readme/workers/main.crb) schedules both tasks
before waiting for either result. Each task yields once and returns `21`.

```rust
use std::babi;

async fn answer() i64 {
    yield;
    return 21;
}

fn main() i64 {
    let left = babi::spawn(answer());
    let right = babi::spawn(answer());

    return left.join() + right.join();
}
```

Each `join()` collects one result. The program returns **42**.

Run the text example below, or substitute `budget` or `workers` for `range`.

```sh
"$compiler" build examples/readme/range/main.crb --stdlib-dir stdlib/src -o build/example
./build/example
echo $?
```

## Read the specifications

[specs](specs/) contains all 22 root Markdown files from
[corboc-rs at 62558b6](https://github.com/omework/corboc-rs/tree/62558b660c63aaef123fec9e203a3e006c618ebd).
Start with the [revised rules](specs/RULES_REVISION.md),
[partial acquisitions](specs/PARTIAL_RESOURCES.md) and
[memory allocation](specs/MEMORY_ALLOCATION.md). The copies are byte-for-byte
snapshots. See the [compiler stages](docs/stages/README.md) for the full pipeline and
[callable contracts](specs/RETURN_CONTRACTS.md) for result clauses and
method properties. Links inside the exact specification copies use the
compiler repository layout. Follow them in the linked compiler revision.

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
