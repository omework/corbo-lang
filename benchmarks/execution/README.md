# Measuring native execution

Build the workload once with `corboc build --profile release` before timing
the executable. Establish the expected result first, then repeat against the
same input, CPU target, native compiler and optimization flags. Record host
and toolchain versions, sample count, elapsed time and peak resident memory.
Keep compiler timings separate. The [backend specification](../../specs/BACKEND_OPTIMIZATIONS.md)
describes the code-generation assumptions.
