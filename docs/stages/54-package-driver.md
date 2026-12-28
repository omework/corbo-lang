# 54 — Package loading, native build commands and check/watch

## Scope and reference

This is compiler tooling and source orchestration. It adapts the package/check/
watch workflow in the sibling `../corboc` repository, especially its README,
`src/packages/`, `src/package_new/`, `src/package_check/` and `src/build_driver/`.
The reference's language, primitive-copy rules, STD and C++20 backend are not
imported. This compiler keeps its own grammar, validation rules, saved stages and
C++17 native runtime. No normative ownership rule changes.

The approved watch scope matches the reference: **`check --watch` only**.
`build --watch` is rejected. Each check is fresh; this is not incremental analysis
or an IDE server. Successful checking does not imply that the current scalar
backend can emit every checked construct.

## Commands

```sh
cargo install --path .
corboc new demo
cd demo
corboc check
corboc check --watch
corboc build
./build/demo

corboc check path/to/package
corboc check path/to/package/src/module/file.crb --watch
corboc check standalone.corbo
corboc build standalone.corbo -o program
corboc build path/to/package -o program
corboc emit-cpp path/to/package -o program.cpp
```

`new NAME` exclusively creates a new child directory containing `package.toml`,
`src/main.crb`, `.gitignore` and README. It refuses existing files or directories,
including empty directories, and does not initialize Git. Names are 1..255-byte
ASCII identifiers; `std` and `runtime` are reserved. A failure after directory
creation reports and retains the partial scaffold. The scaffold's `fn main() {}`
is deliberately valid for this compiler's explicit entry/return contracts.

`check`, `build` and `emit-cpp` accept a file or directory; omission means the
current directory. `.crb` matches the reference; `.corbo` remains accepted for
existing callers. Options can surround the target; `--` terminates options.
Duplicate/unsupported options fail. `-o` belongs to build/emission, `--watch` to
check, and `--cxx EXECUTABLE` to build. `--help` and `--version` are supported.
Status and diagnostics use stderr. `emit-cpp` without `-o` writes only C++ to stdout.

## Manifest and dependency identities

The parser implements the reference's small, strict single-line TOML dialect,
not general TOML. It accepts comments outside strings, bare identifier keys,
single/double quoted nonempty strings, and inline dependency tables. Double
quoted escapes, multiline values and unsupported properties/sections reject.
Literal single quotes permit paths containing backslashes.

```toml
[package]
name = "demo"

[dependencies]
math = { path = "../math" }
codec = { git = "https://example.invalid/codec.git", rev = "0123456789abcdef0123456789abcdef01234567" }

[bin]
name = "demo-program"
```

[Stage 123](123-cmake-dependencies.md) extends dependency entries with
`build`, `subdir`, a `targets` string array and an inline `cmake` options table.
After resolving a local or pinned source, `package.toml` takes precedence
over `CMakeLists.txt` unless the dependency explicitly selects CMake.
The graph saves CMake requests outside the Corbo import namespace.

Only `[package].name`, optional `[bin].name` and `[dependencies]` are supported.
Sections can be reordered; duplicate sections/keys/dependencies reject. An absent
or empty `[bin]` uses the package name. Binary names are portable components of
letters/digits/`_-.`, with at least one letter/digit/underscore, up to 255 bytes;
output paths are supplied with `-o` instead. Native filesystem limits still apply.

Path dependencies resolve relative to the declaring package and use canonical
root identities. A Corbo dependency key must match its manifest name. Graph loading
rejects self-dependency names, cycles, conflicting sources for the same global
package name, and more than 64 packages. The graph is retained by `Checked`;
semantic stages receive saved module/package facts, not filesystem callbacks.

Git dependencies require a full 40- or 64-digit commit hash, normalized to lower
case. Branches/tags/floating refs reject. A subprocess receives arguments directly,
never a shell command string. The loader fetches the exact commit into a private
staging directory, verifies the full commit identity, checks it out detached and
publishes a cache entry. URL plus commit identifies the entry. A cache hit verifies
origin, HEAD and a clean tree, including untracked/ignored additions; it does not
fetch again. Hashing the URL only selects a cache directory: identity checks,
not that hash, authorize reuse. Failed fetch workspaces are removed.
`CORBO_CACHE_DIR` selects the cache; the default is `corboc-rs-cache` under the OS
temporary directory. Git and access to a declared remote are required when an
uncached Git dependency is used. Tests use local repositories, not network access.

A pinned checkout cannot use a path dependency or `src` symlink that escapes its
checkout. Symlink entries below source trees are not followed. Manifests must be
regular files; symlink manifests reject rather than creating an unwatched
configuration input. Corbo lock files are watched as configuration inputs; this
change does not introduce a registry, floating-version solver, lock writer or
compiler/STD revision updater.

## Source loading and scopes

`package::load_sources` discovers files before semantic analysis. Directory names
below `src/` form modules, as in the reference: `src/math/a.crb` and
`src/math/b.crb` are companion files in `demo::math`. Root files share `demo`.
File basenames do not introduce module names. Directory components must be
identifiers. Discovery skips hidden entries, node_modules and symlinks, with a
maximum directory depth of 64. File order is deterministic; a selected file comes
first among its companions so its parsing errors are not masked by another file.

Package namespaces are ordinary registered modules, including the root package.
The compilation root is a synthetic namespace, so a package can contain a
declaration with its own name without duplicating declarations or colliding with
its package symbol. Parent namespaces can have empty synthetic roots. The loader
composes existing AST items for companions; it does not concatenate source text,
rewrite identifiers or create replacement declaration bodies. A logical module
container is not claimed to be one physical source file/CST. Each item's retained
CST/span stays unchanged; `SourceMap` maps every indexed node to its physical
path and owned source text. Semantic diagnostics reuse those saved spans/text for
file, line, column, excerpt and caret. Parser diagnostics convert character
offsets to line/column without treating them as UTF-8 byte offsets.

A directory target initially includes all modules of the selected root package.
A one-shot package-backed file check or build includes its module companions. Both follow
imports and qualified paths into required modules/dependencies/STD. A file below
`src/` uses its nearest enclosing manifest; files outside that context are
standalone and do not load unrelated neighboring sources. Libraries need no main
for check. Missing selected files remain explicit required inputs.

Discovery follows syntactic module prefixes and explicit namespace imports,
including grouped imports and target-enabled conditional sections. It does not
resolve types or bind symbols. The ordinary resolver remains authoritative for
missing/ambiguous names, privacy, imports and semantic path meaning. Explicitly
imported namespaces can anchor subsequent imports within the same module; the
existing fixed-point import mechanism handles that uniformly for root and nested
modules. A bare `Some`, `None`, `Ok` or `Err` expression also requests the
configured std root so the [resolver](10-symbol-resolution.md#standard-variants)
can find its declaration even in a file with no imports. Required companions,
imports and manifest/filesystem failures can still prevent a check.

For [import guidance](124-diagnostics-and-lsp.md#import-guidance), source loading
collects path heads used by the root package, excluding that module's explicit
imports. It checks the selected std tree and any direct `core` dependency.
[Discovery](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/package/sources/std_imports.rs) reads loaded ASTs and
filters other source files by possible public declaration spelling before
checking candidate files with the normal parser and AST builder. It respects
editor overlays and reuses unchanged cached trees. Only active public top-level
declarations contribute paths to `SourceMap`. A candidate alone never adds a
module to `Program` or a file to the watch set. An unreadable or malformed
candidate outside the compilation cannot fail the check. Once imported, it is
a regular dependency and all ordinary diagnostics apply.

The loader saves each module's owning package and direct package dependencies in
Program. Resolver namespace-access checks consume those facts. Loading a
transitive dependency for another package does not make it directly importable
by the root. Existing member visibility still applies. These restrictions are
absent for existing callers that register plain modules without a package graph.

## Explicit entry and compilation stages

`Program::entry_module()` selects an existing module. `entry_scope()` reads its
namespace from saved symbols. Package builds select the package root; file builds
select the file's module, which must provide the supported `main`. Existing
single-AST clients default to ModuleId(0). Changing the entry invalidates memory,
constants and backend resources, retaining the AST and type/ownership analysis.
The backend looks up main in this saved scope. Native configuration reads that
scope's saved global datastack policy instead of assuming the synthetic root.

The driver explicitly orchestrates:

```text
manifest/dependency/source loading -> existing CST parser -> AST builder
  -> Program module registration -> symbol resolution -> complete type analysis
  -> ownership validation -> memory planning -> constant evaluation
  -> [check returns here]
  -> executable backend IR -> C++ emission -> native compilation -> publication
```

`check` creates no build directory or native artifacts and invokes no C++ compiler.
Git dependency resolution can populate its cache. Memory/constant checks still
run, including their explicit compiler limitations. No main is required before
backend emission. Getters and individual stages never run their predecessors.
A failed stage cannot expose a partial successful compilation.

## STD and native artifacts

`--stdlib-dir DIR` overrides `CORBO_STDLIB_DIR`, followed by optional installed
`share/corbo/stdlib/src` discovery relative to the canonical executable. STD uses
ordinary `std` module registration and import rules. Unused STD modules are not
fully parsed. Sources must support **this** compiler's language; the sibling STD
is not silently selected or claimed compatible. No STD implementation is ported.

Native builds use `--cxx`, then the executable named by `CXX`, then `c++`. The value
is one executable path, not shell text or a flags string. The C++17/pthread runtime
header and readable source files are embedded at Rust build time with include_str;
there is one maintained runtime source in `stdlib/native/runtime/`. Installed compilers extract
those inputs into a private build workspace and compile or reuse the matching
native objects without depending on this checkout or a separate runtime archive.
Only packages with CMake dependencies need CMake. They use the same emitted
source and runtime with a generated CMake consumer after emission.
The default package artifact is `PACKAGE/build/[bin.name or package.name]`, even
when called from elsewhere. Standalone files default to `FILE_PARENT/build/STEM`.
Windows filename policy adds `.exe`. Emission supports macOS, Linux and
Windows on x86_64 and aarch64. The Windows build uses a GNU-compatible
64-bit toolchain, includes Winsock before Windows headers, and links
ws2_32, bcrypt and advapi32 after the objects. The driver also supplies
the std synchronization header to native builds. Cross builds need an
explicit target compiler. See [Stage 115](115-stdlib-completion.md) for
execution coverage. `-o` is relative
to the invoking working directory and requires an existing parent directory.

### Native build jobs

`corboc build` accepts one job limit, written `--jobs 4`, `--jobs=4`,
`-j 4` or `-j4`. The valid range is 1 through 2,147,483,647. One requests
serial compilation. By default the driver uses the CPU parallelism available
to the process and falls back to one if detection fails. This setting limits
concurrent native build jobs. It leaves frontend scheduling and the
toolchain's internal threads, including link-time optimization, unchanged.

For a direct build the driver restores cached objects and queues only the
generated program and missing runtime units. A single job runs inline.
Otherwise the [bounded workers](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/batch.rs) take independent units
up to the smaller of the limit and the queue length. Each compiler process
writes its own object in the private workspace. All workers finish before
an SDK retry, linking or workspace removal. The first failure in source
order determines the diagnostic, regardless of completion order. Successful
objects link in the original order. Only a successful link can populate
the runtime cache or replace the published executable.

For CMake projects the driver delegates scheduling to
[the generated build graph](123-cmake-dependencies.md#parallel-native-builds).
The explicit job flag takes precedence over `CMAKE_BUILD_PARALLEL_LEVEL`.
Scheduling changes preserve both kinds of cache. The [build tests](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/tests/packages/parallel.rs)
synchronize two compiler processes to verify overlap, check the concurrency
limit, reverse the order of two failures and verify cache reuse across limits.

### Direct runtime object cache

Without a CMake dependency, the native driver compiles the emitted program
on each build. It checks [cached objects](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/driver/native/runtime.rs)
for the platform, memory and async runtime units separately. The cache lives
under `native-runtime-v1` in the [package cache](#manifest-and-dependency-identities)
selected by `CORBO_CACHE_DIR`. A program edit leaves its key unchanged.

The key covers the embedded runtime sources and headers, target OS and
architecture, compiler command, resolved executable metadata where available,
compiler version, runtime flags, SDK selection and relevant toolchain and
include environment. A profile change produces a separate set of objects.
The generated program keeps its own flags. Runtime units still compile with
exception support and retain their original link order.

On a hit the driver checks the entry's checksum and copies the object to the
private build workspace. On Unix it also checks ownership and write permissions.
Use a trusted cache directory. Checksums detect accidental damage. They do
not authenticate a toolchain or its outputs. Missing or damaged entries
rebuild individually. Successful linking precedes atomic publication of each
new cache entry. A cache write failure leaves the completed build usable.

CMake owns a [separate runtime object target](123-cmake-dependencies.md#builds-caching-and-limits)
so its own configuration and target requirements continue to apply. Neither
build path shares objects with the other. The driver cannot detect arbitrary
in-place changes to external system headers or compiler wrappers. Use a fresh
cache directory after such changes. [CLI regressions](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/tests/packages/incremental.rs)
cover program edits, damaged entries and profile isolation.

### macOS SDK selection

The [native driver](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/driver/native.rs) shares one [selection routine](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/driver/native/sdk.rs)
between direct C++ and CMake builds. Automatic selection applies to local
macOS builds. Cross builds, explicit `SDKROOT` and an explicit CMake
toolchain file for a CMake build bypass automatic selection.

1. With no saved choice, build with the toolchain default. Successful default
   builds need no extra `xcrun` invocation. Only a failed command with both
   `tapi` and `unknown architecture` in stderr triggers fallback.
2. Use `xcrun --show-sdk-path` to locate sibling `MacOSX*.sdk` directories.
   Try them in descending filename order. Stop on success or on an unrelated
   failure. Save a fallback only after compilation and linking succeed.
3. On subsequent builds, validate the saved choice against the current SDK
   inventory, including paths, resolved symlinks and directory modification
   times. Pass the selected SDK first via `-isysroot` for direct builds or
   `CMAKE_OSX_SYSROOT` for CMake. A cached TAPI mismatch discards the hint
   and restarts at the default, skipping the already failed candidate.
   A source error stops the build and leaves the selection intact.

The driver stores a fingerprint and candidate index under
`CORBO_CACHE_DIR/macos-sdk-v1/`, using the usual temporary `corboc-rs-cache`
when no cache directory is configured. A file cannot supply an arbitrary
SDK path. Updates use an atomic rename. Missing, invalid or unwritable cache
entries leave normal discovery available. Keys separate direct and CMake
builds, host architecture, compiler command and version, profile flags and
toolchain environment. Different projects can reuse the same choice across
source edits. The normal native build still checks its own inputs.

[Build-only CLI tests](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/tests/packages/sdk.rs) simulate SDK changes, a
previously working linker rejecting its SDK, toolchain overrides, source
errors, unavailable caches and reuse between compiler processes. See the
[fmt profile](123-cmake-dependencies.md#macos-build-measurement).

### Publishing native artifacts

The driver stages native outputs in a fresh hidden workspace beside the destination.
The CMake consumer compiles in its persistent per-configuration build tree
and copies the successful executable to that workspace.
Only a successful compilation renames its executable onto the destination;
failed checking/compilation leaves an existing executable unchanged. Workspaces
are removed on normal success/error returns. `emit-cpp -o` uses the same atomic
publication pattern. Default build directories are created only after frontend
and backend success. This is not a crash-durable filesystem transaction or a
claim about concurrent builders, malicious filesystem races, or native execution
on untested platforms. Builds never automatically execute user programs.

## Watch representation and transitions

`check FILE --watch` selects only FILE from its own directory, so an
unfinished sibling cannot stop parsing or publish unrelated diagnostics.
The file keeps its package namespace, manifest and target. Normal import and
qualified-name discovery still load the required modules, including their
companion files. A real failure in one of those modules remains visible.
Use `check . --watch` when the entry file depends on unqualified declarations
in a sibling. Directory watch keeps checking all root package modules.

File watch records the directories of imported modules as they are selected,
before parsing them. Each directory covers its direct sources only. The driver
filters the original snapshot to that selection even on failure. Subsequent
polls compare the selected file, module sources and configuration inputs.
A missing imported module can be created while the watch is running.
A sibling edit does not produce a new diagnostic batch. Changing imports on
the selected file refreshes the set on the next attempt.

Watch retains the resolved physical target and package/file context across
failures. Removing a manifest cannot silently reinterpret a package-backed file
as standalone. Removing the selected file reports that file until recreation.
Each attempt rereads manifests and updates transitive local dependency/STD roots;
removed dependency trees stop triggering checks, and new/repointed roots join.
Pinned Git working trees are excluded from polling; manifest pin/URL edits trigger
normal resolution. The polling loop does not fetch or follow remote refs.

`Inputs` records canonical directory roots, explicit selected files and immutable
exclusions. `Snapshot` stores exact relevant file bytes/missing/error states in
an ordered map. Overlapping roots merge by path rather than combining cancellable
hashes. This intentionally uses O(total watched source bytes) memory and rereads
contents; it does not rely on mtimes, lengths or a file-event backend. Relevant
files are `.crb`, `.corbo`, package.toml, CMakeLists.txt and corbo.lock. Hidden entries,
node_modules, root build/target directories and nested symlink entries are ignored.
Unreadable inputs become scan diagnostics and remain retriable.

`Tracker` captures inputs before package/source reads and keeps the earliest
observation when roots overlap. Edits during a slow check therefore remain
different from its baseline at the next poll. New dependency roots are captured
before reading their sources. Immutable exclusions remove both baseline and
subsequent scan data.

`Debounce` compares polls every 250ms. A changed snapshot must repeat unchanged
on the following poll before another fresh check starts. Rapid saves coalesce;
equal-size edits, atomic replacement, addition/deletion and recovery are detected.
Failures stay in the loop. Watch keeps the original target rather than compiling
the changed dependency as a replacement target. Ctrl-C terminates the process.
In human-readable watch mode each check clears the visible screen and returns
the cursor to the top left before any setup or diagnostic output. An interactive
stderr works even when `TERM` is missing or empty. Scrollback stays intact.
Redirected stderr, `TERM=dumb` and JSON output remain append-only.

## Stage inspection files

`--dump-stages DIR` on `check`, `emit-cpp` or `build` saves inspection output from
each successful stage in a new `DIR/compile-PID-N/` directory. Each invocation,
including a watch iteration, gets its own directory. The active output directory
is excluded from watch inputs without excluding the user's source directory.

```sh
CORBO_TIMINGS=1 corboc build main.crb -o main --dump-stages target/stage-results
```

`index.tsv` lists the actual stage, source path, file name and byte count. Its
status is running, complete or failed. Stage files and index updates use a
temporary file and rename; failed stages do not get successful result files.
Requested output I/O errors are reported. Without the flag, no files are written.

Saved results cover grammar, per-source CST/AST and source text, the indexed
Program/source map, symbols, complete type resources, ownership results, memory
plans/addresses, constants and executable IR. Memory/constants/IR inspection views
refer to their earlier-stage inputs instead of expanding those inputs again.
These are streamed Debug representations of actual saved resources. The C++ file
contains the exact emitted source. Native output is a byte-for-byte copy of the
executable with its permissions preserved.

The current files are **inspection-only**. They have no decoder, stable interchange
schema or single-stage resume command. Typed checkpoint/reload work was deferred
by the user to focus on profiling; its approved future contract remains in
[the design record](../design/persisted-stage-artifacts.md).

File writing has its own `dump.STAGE` wall-clock spans. Ownership output is
written after successful ownership analysis, outside that analysis timer. Debug
output can be large; keep dump time and disk usage separate from analysis cost.

## Opt-in stage timings

Launch the normal command with `CORBO_TIMINGS=1` to write monotonic wall-clock
observations to stderr. The option is read once per process; without it, no
timing records are written. It changes no stage order, semantic resource,
validation, optimization or artifact-publication rule.

```sh
CORBO_TIMINGS=1 corboc build main.crb -o main
```

`corboc-timing` tab-separated records use this format:

```text
corboc-timing  begin  id  parent_id  stage  start_ns
corboc-timing  end    id  elapsed_ns
```

Zero identifies no parent. IDs are process-unique; nesting is thread-local.
Times are nanosecond duration representations, not a promise of nanosecond
measurement accuracy. A guard closes on ordinary success or failure, so an end
record is not proof of success; compilation diagnostics/status remain authoritative.
Diagnostic write failures do not change the compilation result.

The compilation root includes the normal CLI invocation and disposal of its
completed Program. Children cover package loading; grammar/CST/AST/Program
assembly; symbols; types and their existing subpasses; ownership; memory;
constants; backend IR; C++ emission; and native work. Native children distinguish
setup, generated-program compilation and linking. Direct builds emit
`native.runtime.lookup` per object and `native.runtime.platform`,
`native.runtime.memory` or `native.runtime.async` only for actual compiles.
CMake reports configuration and build times. SDK retries produce additional spans.

Worker spans inherit their native parent and may overlap. To calculate
self wall time, subtract the union of direct child intervals from the
parent interval. Each interval starts at `start_ns` and ends at `start_ns`
plus `elapsed_ns`. Adding overlapping durations double counts elapsed time.
The parent duration includes subprocess waits.

### Address construction detail

Set both timing variables for an aggregate breakdown of `memory.addresses`.

```sh
CORBO_TIMINGS=1 CORBO_ADDRESS_TIMINGS=1 corboc build main.crb -o main
```

[AddressProfile](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/src/timing/addresses.rs) accumulates the duration
of repeated queries locally. After address construction succeeds the driver
writes one tab-separated record per phase to stderr, including zero counts.
The five columns are `corboc-address`, phase name, call count, inclusive
nanoseconds and self nanoseconds. A self duration excludes all timed work
nested inside that phase. Summing self durations gives the measured portion
of address construction. The enclosing stage also covers setup, result
publication and diagnostic output.

The detailed rows partition work already inside the normal stage timer.
Keep them separate from the `corboc-timing` span stream. Fine-grained clock
reads have a cost, so use ordinary timing alone for comparisons with older
builds. [Measurement 104](../measurements/104-address-coverage.md) describes
the original query counts and the paired hex measurements.

[Stage 104](104-exact-bindings.md) leaves four rows, `Reservations`,
`Values`, `Dependencies` and `Bounds`. The counters for scanning slots,
computing geometry and publishing coverage in measurements 104–106
belong to the removed pass.

The [full hex timing script](https://github.com/omework/corboc-rs/blob/62558b660c63aaef123fec9e203a3e006c618ebd/docs/measurements/80-time-hex-stages.py) invokes this
same driver on the original hash-verified fixture. It records compiler/source
hashes, raw nested observations, accounting checks, wall time, peak RSS and the
actual generated binary's exit status. It introduces no separate compiler path.

Coverage verifies opt-in behavior, balanced parent/end records, byte-identical
C++ with timing on/off, normal failure boundaries and absence of artifacts,
individual native units/linking, and execution returning 42.

## Verification

Unit coverage: strict manifests and names; exclusive scaffolds; source/CST/span
provenance; companion and namespace imports; selected-file isolation; dependency
cycles/names/direct access; explicit STD and standalone isolation; entry selection,
policy lookup and invalidation; exact-content/debounce and scan exclusions.

CLI integration coverage: creation, check without a C++ toolchain, legacy emission,
invalid options, default/custom/explicit and standalone native artifacts, runtime
execution, failure publication/workspace cleanup, watch syntax/semantic recovery,
atomic saves, deletion/recreation, transitive local dependency edits, graph refresh,
removed dependency exclusion, manifest deletion/recreation, ignored artifacts,
local pinned Git cache reuse/tamper rejection, and installed STD discovery through
an executable symlink. Module-discovery tests also keep import-alias contexts
separate between modules.

```sh
cargo test
```

The completed run passed 1,002 unit tests, 15 integration tests and 2 doctests.

Native execution and watch integration are exercised on macOS ARM64. Existing
Rust/native regression suites are also run; these checks do not claim new Linux,
Windows or interactive-PTY execution evidence. The later [std integration results](115-stdlib-completion.md) supersede
this historical execution matrix. Constant ownership and
materialization policy remain **provisional, to be challenged**.

See [backend guarantees and build profiles](55-backend-optimizations.md) for
systematic restricted/non-null scalar acquisitions, virtual pointer binding, exception
boundaries, release/debug profiles and explicit target/CPU/tuning selection.

## Diagnostic and editor boundary

The normal driver now exposes private preparation, resolution, typing and
validation boundaries so the language server can schedule the same stages
on open buffers. Compiler errors cross this boundary as structured reports.
See [Stage 124](124-diagnostics-and-lsp.md) for the CLI and LSP contracts.
