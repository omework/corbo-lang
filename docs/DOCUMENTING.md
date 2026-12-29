# Maintaining the installed library documentation

The [English](../README.md) and [French](../README-fr.md) tours use identical
standalone Corbo programs in `rust` fences for GitHub highlighting. Put a
unique name and the expected outcome in an HTML comment directly above each
fence. Use `<!-- corbo example exit=42 -->` for a runnable program or
`<!-- corbo example error=E0402 -->` for an intentional diagnostic.
A program with output can specify `stdout=2\n1\n` after its exit code.

For programs mirrored under [examples](../examples), edit the source first.
`python3 scripts/stdlib_docs.py --check` checks the four named mirrors and
compares the two tours including their expectations. To exercise the content,
run `python3 scripts/check_readme.py --compiler target/release/corboc`.
It checks each rejection with `corboc check` and builds and runs each valid
program in a fresh temporary directory. Review native examples before running.

Use [specs](../specs) for language decisions and [stages](stages/README.md)
for implementation details. Link directly to files in the tree. Update the
compiler, library, examples and tests together when a contract changes.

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
example listings in both READMEs. The earlier comment audit is preserved in the pre-consolidation tag.

## Evidence

Run the [relevant clients](../stdlib/README.md#running-the-migration-tests).
Record revision, platform, expected output, diagnostics and known limits in
a cycle report. Link it from the [verification matrix](VERIFICATION_MATRIX.md).
Keep source inventory, C++ emission, native execution and independent audit
claims separate.
