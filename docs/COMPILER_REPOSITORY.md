# Build and test Corbo in one checkout

The [root manifest](../Cargo.toml) builds the Rust library `corboc_rs`
and executable `corboc` from [compiler/src](../compiler/src).
The executable includes the language server. See [installation](../compiler/README.md#how-to-install)
for platform requirements. All paths below start at the root of `corbo-lang`.

```sh
cargo build --locked --release
compiler="$PWD/target/release/corboc"
export CORBO_STDLIB_DIR="$PWD/stdlib/src"
mkdir -p build
"$compiler" check examples/ownership/batch
"$compiler" emit-cpp examples/ownership/batch -o build/batch.cpp
"$compiler" build examples/ownership/batch -o build/batch
./build/batch
echo $?
```

The example exits with 42. On Windows use the executable suffix `.exe`.
With a custom Cargo target directory, point `compiler` at that release binary.
Run `"$compiler" check examples/ownership/batch --watch` to check changes on save.

## What to rebuild

- The compiler reads Corbo modules from [stdlib/src](../stdlib/src) when it
  compiles an application. Pass `--stdlib-dir stdlib/src` to select this
  checkout explicitly for one command.
- Changes to the [grammar](../compiler/src/corbo.ebnf), [native runtime](../stdlib/native/runtime)
  or [compiler support header](../stdlib/native/compiler-support.hpp) require
  rebuilding the compiler. The [native driver](../compiler/src/driver/native.rs)
  embeds runtime sources. The CMake tests exercise the standalone runtime.
- For an installed compiler, rerun `cargo install --locked --path .` and
  restart running watchers and language servers. Use `command -v corboc`
  to identify the active executable.
- The [OpenSSL adapter](../stdlib/native/openssl-cxx) is opt-in. Pass
  `--cxx "$PWD/stdlib/native/openssl-cxx"` when using that provider.

## Example checks

The [README examples](../README.md) and [two additional examples](../examples/README.md)
return their computed values as process exit codes. Build and verify them with
the following commands after the release build.

```sh
compiler="$PWD/target/release/corboc"
mkdir -p build
export CORBO_STDLIB_DIR="$PWD/stdlib/src"
run_example() {
    "$compiler" check "$1" --stdlib-dir stdlib/src
    "$compiler" build "$1" --stdlib-dir stdlib/src -o "$PWD/build/example"
    result=0
    ./build/example || result=$?
    printf '%s returned %s (expected %s)\n' "$1" "$result" "$2"
    test "$result" -eq "$2"
}
run_example examples/ownership/batch 42
run_example examples/collections/budget/main.crb 36
run_example examples/basics/range/main.crb 0
run_example examples/async/workers/main.crb 42
run_example examples/networking/main.crb 42
run_example examples/cmake/calculator 42
```

The CMake example needs CMake 3.21 or later. It builds a local dependency.
See the [contribution guide](../CONTRIBUTING.md) for full test commands.
