# Maintaining the installed library documentation

The [English](../README.md) and [French](../README-fr.md) entry points
share one [executable program](../examples/current/src/main.crb). Change
the source, update both code blocks and run the package with
`--stdlib-dir stdlib/src`. Check exit status 42. Prefer links to tested
clients when a guide needs to show only part of a program.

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
two README examples. The earlier comment audit remains available as
`scripts/legacy_stdlib_docs.py` for the old source layout.

## Evidence

Run the [relevant clients](../stdlib/README.md#running-the-migration-tests).
Record revision, platform, expected output, diagnostics and known limits in
a cycle report. Link it from the [verification matrix](VERIFICATION_MATRIX.md).
Keep source inventory, C++ emission, native execution and independent audit
claims separate. The older C-backend documentation harness and the
`examples/features` manifest describe the preceding edition.
