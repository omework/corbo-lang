# Gzip and Zstandard streams

[Gzip](../../stdlib/src/compression/gzip/stream.crb) · [Zstandard](../../stdlib/src/compression/zstd/stream.crb)

The caller supplies initialized buffers and the workspace required by the
selected codec. The streaming constructors take scoped Handles to these
resources. Keep independent input, output and scratch regions. Size each
region for its element type before constructing it.

Use `consumed()` to track accepted input. A partial write can leave pending
output. Provide space to drain it before reusing the input. Check `finished()`
for frame completion. The next frame may already be present in the same
source. `reset()` prepares the cursor for another frame. End the adapter
before using its buffers directly again.

| Example | What to inspect |
| --- | --- |
| [Gzip round trip](../../stdlib/tests/gzip_stream.crb) | Staging sizes, Handles and reset |
| [Zstandard round trip](../../stdlib/tests/zstd_stream.crb) | Workspace and frame boundaries |
| [Limits](../../stdlib/tests/stream_limits.crb) | Backpressure and finite capacity |

The [library guide](../../stdlib/README.md) lists the separate whole-buffer
functions and their workspace budgets.
