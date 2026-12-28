# Build with corboc-rs

[Documentation](README.md) · [Compiler source](https://github.com/omework/corboc-rs/tree/62558b660c63aaef123fec9e203a3e006c618ebd)

The README examples and [specifications](../specs/) use commit `62558b660c63aaef123fec9e203a3e006c618ebd`.
The [stage guides](stages/README.md), design notes, measurements and
reproducers describe the compiler checkout. Run their Cargo commands there.
Links to compiler sources and raw logs use the pinned revision or the
historical revision of a measurement. See the [sync report](cycles/STDLIB_62558B6.md)
for the tests run against this standard library.

For a fresh checkout, start in `corbo-lang` and create a sibling checkout.
Skip the clone if you already have this revision. Keep active work in another
checkout intact.

```sh
git clone https://github.com/omework/corboc-rs.git ../corboc-rs
git -C ../corboc-rs switch --detach 62558b660c63aaef123fec9e203a3e006c618ebd
```

Use current stable Rust and Cargo, Python 3 and a C++17 compiler. From the
root of this repository, build and select the source tree explicitly.

```sh
root="${CORBOC_SOURCE_ROOT:-../corboc-rs}"
cargo build --manifest-path "$root/Cargo.toml" --locked --release
compiler="$root/target/release/corboc"
export CORBO_STDLIB_DIR="$PWD/stdlib/src"
mkdir -p build
"$compiler" check examples/current
"$compiler" emit-cpp examples/current -o build/batch.cpp
"$compiler" build examples/current -o build/batch
./build/batch
echo $?
```

The last line prints `42`. On Windows use the executable suffix `.exe`.
When using a custom Cargo target directory, point `compiler` at that release
binary. The compiler also accepts `--stdlib-dir "$PWD/stdlib/src"` for one
invocation. Run `"$compiler" check examples/current --watch` to repeat checks
on saves. Use `build` separately for a native executable.

The Cargo package builds an executable named `corboc`. If compilation stops
on `leaves` in the standard library, check which binary the shell and editor
use. Install the matching revision and restart any running watcher or language
server after replacing its executable.

```sh
cargo install --locked --path "$root"
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
command -v corboc
corboc check examples/current --stdlib-dir stdlib/src
```

## Which files affect the binary?

- The compiler resolves Corbo imports from the selected `stdlib/src`. Editing
  these files takes effect the next time you compile the consuming program.
- The [driver](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/driver/native.rs)
  embeds the native runtime when compiling **corboc-rs**. The C++ emitter
  also embeds `stdlib/native/compiler-support.hpp`. Keep those files aligned
  with the compiler checkout and rebuild the compiler for native changes.
  Running CMake separately tests the ABI in this checkout.
- The [OpenSSL adapter](../stdlib/native/openssl-cxx) is opt-in. Pass
  `--cxx "$PWD/stdlib/native/openssl-cxx"` for programs using that provider.

The old `corbo.lock` procedure, `../corboc` and the in-tree prototype are
historical. Check [the migration report](cycles/STDLIB_45B3684.md) before
comparing results across compiler revisions.
