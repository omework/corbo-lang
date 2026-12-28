# Measurements

- [Compiler stage probe](compilation/profile_ownership_state.rs) uses the normal
  package loader and frontend. Build with
  `cargo build --release --locked --example profile_ownership_state`.
- [Execution measurements](execution/README.md) use a compiled native executable.
- [Historical measurements](../docs/measurements/) include raw timings and
  the compiler revisions that produced them. Use the recorded revisions for
  historical command lines and directory layouts.
