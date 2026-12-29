# Files and buffered streams

[Français](FILE-fr.md) · [File](../../stdlib/src/io/file.crb) · [Modes and errors](../../stdlib/src/io/options.crb)

`File::open` opens an existing path with the chosen mode. Use `File::create`
when you need explicit permissions. Handle `Result` before using the file.
`read` and `write` operate at the current position. `read_at` and `write_at`
accept byte offsets. Check the returned byte count. Short transfers are
possible. The writable span of a `[u8]` buffer is its initialized extent.

Import `std::io::File` for blocking operations and `std::io::asyn::File`
for the [async API](../../stdlib/tests/async_file.crb). Both use the modes and
errors from `std::io`. The async methods return Futures. Wait with `.await`
inside async code. From synchronous code, [launch the async caller with Babi](ASYNC_API.md).

## Buffer without giving up the stream

The [buffered writer](../../stdlib/src/io/buffered/buffered.crb) owns its
buffer and a scoped Handle to the stream. In a function returning a
compatible error, a write can be expressed as follows.

```corbo
{
    let writer = BufWriter<FileError,File>::new(Handle::new(file));
    let count = writer.write(data)?;
    writer.flush()?;
}
```

Handle short writes before leaving the block. Explicit `flush` lets
the caller observe a failure. The block ending gives access to `file`
back to its caller. A reader can read ahead, so finish processing buffered
input before resuming direct reads. The [file example](../../stdlib/tests/buffered_file.crb)
checks counts, flush and the subsequent file position.

[Public file operations](../../stdlib/tests/public_file.crb) ·
[Error handling](../../stdlib/tests/public_file_errors.crb) ·
[Async buffering](../../stdlib/tests/async_buffered.crb) ·
[Rejected overlapping use](../../stdlib/tests/negative/buffered_masked.crb)
