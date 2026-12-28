# Executable examples

Use the [build commands](../docs/COMPILER_REPOSITORY.md#example-checks)
to compile and check the exit codes.

| Example | Demonstrates | Exit |
| --- | --- | ---: |
| [Batch](ownership/batch/src/main.crb) | Partial acquisition across an async call | 42 |
| [Budget](collections/budget/main.crb) | Vector construction in a loop | 36 |
| [Text](basics/range/main.crb) | UTF-8 byte ranges | 0 |
| [Workers](async/workers/main.crb) | Concurrent tasks with Babi | 42 |
| [Networking](networking/main.crb) | Parsing an IPv4 socket address locally | 42 |
| [CMake](cmake/calculator/src/main.crb) | Calling a linked C++ library | 42 |
