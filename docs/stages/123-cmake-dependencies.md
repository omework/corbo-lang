# 123 — CMake libraries in Corbo packages

[Package driver](54-package-driver.md) · [Native blocks](65-native-blocks.md) · [Dependency strategy](../../specs/EXTERNAL_DEPENDENCIES.md)

## Try a project with two libraries

From the repository root with CMake 3.21+, a working C/C++ toolchain and a
compatible build generator on PATH, run the [calculator](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/examples/cmake/calculator/src/main.crb).

```sh
cargo build --locked
target/debug/corboc build examples/cmake/calculator
examples/cmake/calculator/build/calculator
echo $?
```

The program exits with 42. The [manifest](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/examples/cmake/calculator/package.toml)
declares one dependency.

```toml
[dependencies]
math = { path = "../awesome-math", targets = ["geometry"] }
```

| Identifier | Meaning |
| --- | --- |
| `math` | Name in this Corbo package's manifest |
| `../awesome-math` | Source directory relative to this manifest |
| `AwesomeMath` | CMake project name |
| `geometry` | Selected library target defined in [CMakeLists.txt](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/examples/cmake/awesome-math/CMakeLists.txt) |
| `geometry/rectangle.hpp` | C++ header provided through the target's public include directory |
| `geometry::area` | C++ function declared in that header |

The caller writes an ordinary Corbo wrapper. The target's own link to
`arithmetic` makes its implementation available to the final executable.

```corbo
fn area(width: read i64, height: read i64) i64 {
    let result: i64 = 0;
    unchecked {
        @c++(includes={"geometry/rectangle.hpp"}) {
            ${result} = geometry::area(${width}, ${height});
        }
    }
    return result;
}
```

The header and the C++ name come from the library. There is no `use math`
or automatically generated Corbo API. A Corbo wrapper package can export
`pub fn area` and declare the native dependency privately. Its clients use
ordinary Corbo imports. All generated blocks share one program translation
unit, so public native settings and headers must be compatible across wrappers.

## Source selection

The [manifest parser](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/package/manifest.rs) accepts single-line
inline tables in the existing `[dependencies]` section. Each entry supplies
either a local `path` or `git` and a full 40- or 64-digit commit `rev`.
The Git example below uses an illustrative revision.

```toml
[dependencies]
codec = { git = "https://example.org/codec.git", rev = "0123456789abcdef0123456789abcdef01234567", subdir = "native", targets = ["Codec::Reader", "Codec::Writer"] }
images = { path = "../images", build = "cmake", cmake = { BUILD_TESTING = false, IMAGE_FORMAT = "png" } }
```

1. Resolve the source with the existing local or pinned Git resolver. An
   optional `subdir` selects a directory inside that source. Absolute paths,
   parent traversal and symlink escapes in this field fail.
2. Prefer `package.toml`, even when `CMakeLists.txt` also exists. A bad
   manifest fails. Explicit `build = "cmake"` selects CMake in a mixed tree.
   Explicit `build = "corbo"` requires a Corbo manifest. Passing CMake options
   alone cannot bypass a Corbo wrapper.
3. Otherwise require a `CMakeLists.txt`. A native dependency contributes
   build requirements to `Graph.native`. Only actual Corbo packages enter
   the source and module maps. A selected file inside a package uses the
   package graph too.
4. The optional `cmake` table sets project cache variables. Values are
   nonempty strings or booleans. Use strings for numbers. The driver owns
   `CMAKE_*` and `CORBO_*`. Cache settings apply across the generated project.
   Conflicting values for one key fail during package loading.

## Selection at build time

`check`, `check --watch` and `emit-cpp` resolve sources and validate manifest
structure. They can populate the pinned Git cache. They never configure or
build CMake projects. Changes to a local `CMakeLists.txt` trigger watch checks.
Header availability, target names and link success are build-time checks.

After normal IR and C++ emission, [the driver](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/driver/native/cmake.rs)
generates a consumer with [this template](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/driver/native/consumer.cmake).
Each canonical project directory is added once with a separate binary directory
and `EXCLUDE_FROM_ALL`. Only the requested targets and their dependencies
need to build. Each package's request is checked independently.

- Enumerate the configured directory's [buildsystem targets](https://cmake.org/cmake/help/latest/prop_dir/BUILDSYSTEM_TARGETS.html)
  and its subdirectories. Static, shared, object and interface libraries
  qualify. An interface library can supply headers alone.
- With no `targets`, select exactly one candidate. Zero is an error. For
  several, list the candidates and require an explicit choice.
- An explicit nonempty list selects each named target. A visible alias such
  as `Math::Geo` must resolve to a candidate in that project. Aliases do
  not add automatic candidates. Unknown names, another project's targets,
  executables, module plugins and custom targets fail before linking.
- Link through CMake's [target_link_libraries](https://cmake.org/cmake/help/latest/command/target_link_libraries.html).
  CMake propagates public headers, definitions, compile features, options
  and transitive link dependencies. Corboc never guesses artifact names.

The runtime is a separate object target with its existing exception handlers.
Generated Corbo C++ uses the normal profile, C++17 minimum and disabled native
exceptions. The dependency owns its compile rules. No C++ exception may escape
into the generated caller. Use an exception-catching adapter in the library
where required. The wrapper author remains responsible for representation,
bounds, retention, cleanup, thread safety and the accuracy of checked contracts.

## Builds, caching and limits

Corboc invokes CMake with separate process arguments. It selects Debug or
Release at configuration and build time for single- and multi-configuration
generators. It uses the driver's selected C++ compiler. Cross builds need an
explicit target compiler and a compatible `CMAKE_TOOLCHAIN_FILE` for both
languages. The consumer checks the configured OS, architecture and pointer
width. This cannot prove compatibility of all external ABIs.

Builds use `PACKAGE/build/.corbo-cmake/<configuration>/`, including with
`-o`. Each configuration has a private consumer source tree, a binary tree
and a build lock. The key covers the generated project and profile, source
directories (including Git revisions), compiler identity, CMake arguments,
toolchain file contents and selected environment settings. It also covers
the two CMake templates, embedded runtime and regular file contents in declared
dependency trees. Generated application C++ is compared separately under the
configuration lock. Traversal skips Git metadata, the root package build output
and the requested executable. It does not descend into directory symlinks.

This avoids a stale build reproduced with GNU Make 3.81 when a header
changed twice within a filesystem timestamp interval. A regression test
keeps both file size and modification time unchanged while editing a header.
The changed program returns 43 instead of the earlier 42.

The driver reconfigures and asks CMake to build `corbo_program` on every
invocation. Unchanged builds reuse the same objects and executable.
The [application subdirectory](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/driver/native/program.cmake)
isolates the generated compilation unit from the runtime object target and
dependency builds. Under the lock, the driver compares the exact bytes of
`program.cpp`. A change discards only `build/corbo_app_private` and the
private staged executable, then replaces the source atomically. The next
build compiles that unit and relinks even after a same-tick edit or a return
to an earlier revision. Other outputs, including dependencies that place
archives under `out/`, stay intact.

CMake retains control over usage requirements and any additional rebuilds
required by the dependency itself. The application still compiles without
exceptions. The runtime keeps exception support. A change to a declared
dependency, runtime, toolchain or other configuration input can select a
fresh tree. The generator tracks additional inputs outside those trees.
Clear stale configurations after changes to untracked SDK inputs or to
recover space when older shared-library builds are no longer in use.

The driver stages a successful executable beside the requested destination
and renames it into place. A failed build leaves the previous executable
file intact. Shared libraries can remain in the build tree. Keep that tree
available when running locally. Redistribution, Windows DLL deployment and
relocation of shared dependencies require platform packaging.

**Build only trusted dependencies.** Configuration and build scripts run
with the user's privileges. An isolated output directory provides no security
sandbox. Projects must support inclusion via `add_subdirectory` and expose
linkable targets. Standalone-only builds, installed-package-only exports,
conflicting target names, missing SDKs and incompatible usage requirements
may need a project-provided adapter. Native-free packages retain the direct
compiler driver and have no CMake prerequisite.

## Verification

Run `cargo test --locked --lib package::` and
`cargo test --locked --test packages -- cmake:: incremental::`. The [CLI tests](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/tests/packages/cmake.rs)
and [incremental tests](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/tests/packages/incremental.rs) exercise
real local builds, a pinned Git C dependency behind a Corbo wrapper,
configured target selection, an interface library, cache reuse, source and
revision changes, missing tools, diagnostics and failure publication. The Unix
shared-library test executes a custom output path. Multi-configuration coverage
uses `CMAKE_GENERATOR="Ninja Multi-Config"` with Ninja installed.

## macOS build measurement

The [SDK selection cache](54-package-driver.md#macos-sdk-selection) avoids
repeating failed CMake configurations on a machine whose linker rejects
the default SDK. The successful configuration still runs each time.

This build-only profile used a release `corboc`, macOS arm64, CMake 4.0.1
and [fmt 11.2.0](https://github.com/fmtlib/fmt/tree/40626af88bd7df9a5fb80be7b25ac85b122d6c21).
The default SDK and two alternatives failed before `MacOSX26.sdk` succeeded.

```toml
[package]
name = "fmt_demo"

[dependencies]
fmt = { git = "https://github.com/fmtlib/fmt.git", rev = "40626af88bd7df9a5fb80be7b25ac85b122d6c21", targets = ["fmt::fmt"] }
```

```corbo
fn formatted_length(value: read i64) i64 {
    let length: i64 = 0;

    unchecked {
        @c++(includes={"fmt/format.h"}) {
            auto text = fmt::format("Corbo {}", ${value});
            ${length} = static_cast<std::int64_t>(text.size());
        }
    }

    return length;
}

fn main() i64 {
    return formatted_length(42);
}
```

Save the files as `package.toml` and `src/main.crb`. With no explicit SDK or
toolchain override, use `CORBO_TIMINGS=1 corboc build .`. Keep the same
`CORBO_CACHE_DIR` and build directory between attempts. For each attempt
sum `native.cmake.configure` and report `compilation` as the inclusive total.

| Unchanged rebuild, median of five alternating runs per compiler | Before (f8f2093) | With cached SDK |
| --- | ---: | ---: |
| Configure attempts | 4 | 1 |
| Total CMake configure time | 933.11 ms | 43.44 ms |
| CMake build command | 105.48 ms | 105.41 ms |
| Entire build | 1,162.53 ms | 271.78 ms |

With the Git checkout available and separate empty build directories, the
first build took 3.89 s and a second project using the saved SDK took 2.86 s.
A separate fully cold build including the Git fetch took 4.47 s, then 276 ms
for the unchanged repeat. Those are single measurements. The final executable
contained `fmt::v11::vformat` according to `nm -C`. It was never executed.

### Editing one instruction

Using the same fmt package, change only `return formatted_length(42);` to
`return formatted_length(43);`. Repeat with 44 through 47, building once
after each edit. Each compiler starts from its own empty application build
directory with the same pinned checkout and working SDK already cached.
Exclude the initial build and the final unchanged build from the medians.
The baseline is `01be421` with SDK selection caching already enabled.

| Median of five edits, macOS arm64, release, Unix Makefiles | Before | After |
| --- | ---: | ---: |
| Package graph | 27.15 ms | 28.62 ms |
| CMake configuration | 448.05 ms | 46.44 ms |
| CMake build and link | 2,152.51 ms | 335.50 ms |
| Whole compilation including Corbo stages | 2,720.37 ms | 511.35 ms |

Each edit used a previously unseen program so results could not come from
restoring an earlier executable. Comparing paths and nanosecond modification
times after every build showed that all three runtime objects, both fmt
objects and `libfmt.a` stayed unchanged. Only `program.cpp.o` and the private
linked executable were rebuilt before publication. The resulting arm64
executable still contained `fmt::v11::vformat`. No fmt executable was run.

The final unchanged build took 285 ms. CMake configuration and its dependency
checks still run. These figures measure edit builds on this machine, with
no claim of a speedup for the first build.

### Parallel native builds

The [native job limit](54-package-driver.md#native-build-jobs) applies to
`cmake --build`. The driver passes `--parallel N` for an explicit `--jobs N`
or `-j N`. Without a flag it leaves a configured `CMAKE_BUILD_PARALLEL_LEVEL`
to CMake, otherwise it passes the available CPU count. CMake schedules its
own targets, including the application, runtime and library dependencies.
The driver keeps the existing configuration lock and waits for the build
to succeed before copying the executable. Changing the limit alone leaves
the configuration key, object files and generated source unchanged.

For the fmt example above, the table gives medians of five independent
sequences per compiler setting on macOS arm64 with 12 available CPUs,
CMake 4.0.1, Unix Makefiles and the release profile. Each sequence used
a fresh build directory with the checkout and working SDK already cached.
Build with `CORBO_TIMINGS=1`, change only `formatted_length(42)` to
`formatted_length(43)`, build again and then repeat without editing.
Leave `CMAKE_BUILD_PARALLEL_LEVEL` unset. The `--jobs 1` column uses the
updated compiler as a serial control.

| Median time | Previous driver (`dd5979d`) | `--jobs 1` | Default |
| --- | ---: | ---: | ---: |
| Clean build, whole pipeline | 2,745.26 ms | 2,735.42 ms | 1,667.06 ms |
| Clean build, CMake configuration | 447.51 ms | 448.71 ms | 447.44 ms |
| Clean build, CMake build and link | 2,176.97 ms | 2,166.53 ms | 1,102.75 ms |
| One instruction changed, whole pipeline | 476.73 ms | 474.58 ms | 451.50 ms |
| Unchanged rebuild, whole pipeline | 268.34 ms | 268.57 ms | 243.84 ms |

The clean build took 39.3% less wall time than the previous driver.
Most of the saving came from the CMake build and link step. On an edit,
cached libraries and runtime objects already leave little work to overlap.
The measured warm times include build-system dependency checks. The
resulting arm64 binary contained `fmt::v11::vformat` according to `nm -C`.
No fmt executable was run.
