# Maintaining the installed library documentation

The [English](../README.md) and [French](../README-fr.md) entry points
share the [batch package](../examples/current/src/main.crb), followed by
[standalone examples](../examples/readme) in alphabetical directory order.
Use `rust` fences for GitHub highlighting. The source in each block is Corbo.
Edit the runnable source first, then update both READMEs and run
`python3 scripts/stdlib_docs.py --check`. Verify each exit status with the
[example commands](cycles/STDLIB_62558B6.md).

The [specs directory](../specs/) mirrors every root Markdown file from the
[documented compiler revision](COMPILER_REPOSITORY.md). Keep copies exact,
including filenames, and update the revision links when refreshing the snapshot.

Copy the compiler’s Markdown pages under `docs/` and `articles/` to matching
locations. In those pages, direct root specification links to `specs/` and
link compiler-only sources and raw measurement files to the pinned commit.
Keep the local English and French guides, examples and editor packages.

## Source indexes

Keep SPDX notices and third-party credits. Document behavior in the source.
Use `//!` for the purpose of the module and `///` for declarations.
Explain units, capacity, ownership, failure behavior and cleanup where they
affect the caller. For native code, record the bounds, lifetime, alignment
and synchronization obligations of unchecked callers.

```sh
python3 scripts/stdlib_docs.py > docs/STDLIB.md
python3 scripts/stdlib_docs.py --runtime > docs/RUNTIME.md
python3 scripts/stdlib_docs.py --check
```

The generator indexes source headings and C ABI names with file and line
links. It includes internal modules and target-specific branches. It does
not infer type resolution, target availability, completeness of comments
or effective visibility. The check compares both generated files and the
example listings in both READMEs. The earlier comment audit remains available as
`scripts/legacy_stdlib_docs.py` for the old source layout.

## Evidence

Run the [relevant clients](../stdlib/README.md#running-the-migration-tests).
Record revision, platform, expected output, diagnostics and known limits in
a cycle report. Link it from the [verification matrix](VERIFICATION_MATRIX.md).
Keep source inventory, C++ emission, native execution and independent audit
claims separate. The older C-backend documentation harness and the
`examples/features` manifest describe the preceding edition.
