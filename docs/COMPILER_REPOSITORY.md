# Build with corboc-rs

[Documentation](README.md) · [Compiler source](https://github.com/omework/corboc-rs/tree/7e197ea1b110b9c1b4c9848487bdad0ac9af4069)

The README examples and [specifications](../specs/) use commit `7e197ea1b110b9c1b4c9848487bdad0ac9af4069`.
For a fresh checkout, start in `corbo-lang` and create a sibling checkout.
Skip the clone if you already have this revision. Keep active work in another
checkout intact.

```sh
git clone https://github.com/omework/corboc-rs.git ../corboc-rs
git -C ../corboc-rs switch --detach 7e197ea1b110b9c1b4c9848487bdad0ac9af4069
```

Use current stable Rust and Cargo, Python 3 and a C++17 compiler. From the
root of this repository, build and select the source tree explicitly.

```sh
root="${CORBOC_SOURCE_ROOT:-../corboc-rs}"
cargo build --manifest-path "$root/Cargo.toml" --locked --release
compiler="$root/target/release/corboc-rs"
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

## Which files affect the binary?

- The compiler resolves Corbo imports from the selected `stdlib/src`. Editing
  these files takes effect the next time you compile the consuming program.
- The [driver](https://github.com/omework/corboc-rs/blob/7e197ea1b110b9c1b4c9848487bdad0ac9af4069/src/driver/native.rs)
  embeds the native runtime when compiling **corboc-rs**. The C++ emitter
  also embeds `stdlib/native/compiler-support.hpp`. Keep those files aligned
  with the compiler checkout and rebuild the compiler for native changes.
  Running CMake separately tests the ABI in this checkout.
- The [OpenSSL adapter](../stdlib/native/openssl-cxx) is opt-in. Pass
  `--cxx "$PWD/stdlib/native/openssl-cxx"` for programs using that provider.

The old `corbo.lock` procedure, `../corboc` and the in-tree prototype are
historical. Check [the migration report](cycles/STDLIB_45B3684.md) before
comparing results across compiler revisions.
