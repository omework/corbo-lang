# Corbo standard library

The Corbo rewrite uses ordinary Zero Ref ownership, bounded storage and
the shared compiler pipeline. [The migration ledger](MIGRATION.md) covers
107 reference files. [Review decisions](../docs/stages/115-stdlib-completion.md)
describe the changed contracts and platform limits.

## Finding an import

The public path follows the module that declares the item. For example,
[`Vector`](src/collections.crb) belongs to the std root and
the blocking [`Mutex`](src/sync/mutex.crb) belongs to `std::sync`.

```corbo
use std::Vector;
use std::sync::Mutex;

fn inspect(items: read Vector<i64>, counter: read Mutex<i64>) {}
```

If you write `use std::collections::Vector;` or `use std::Mutex;`,
`corboc check` can suggest the public path from the selected std tree.
For a grouped import, remove the misplaced name from the group and import
it separately. See [import diagnostics](../docs/stages/124-diagnostics-and-lsp.md#import-guidance).

## Installed APIs

| Module | API | Behavior |
| --- | --- | --- |
| `std::WeakHandler` | `WeakHandler<T>::new(...)`, `*h`, `deref_opt`, `free` | Independent target. Resolve conditionally and explicitly free once in Corbo or C++. [Example](tests/weak_handler.crb) |
| `std::Handle` | `Handle<T>::new(value)`, `deref`, `*handle` | Exclusive scoped access. A holder inherits the limit and `!send`. [Example](tests/handle.crb) |
| `std::bytes` | `content_eq(left: read [u8], right: read [u8])` | Equal initialized lengths and bytes, including empty ranges |
| `std::num` | `min_i64(left, right)` | Minimum of two signed 64-bit inputs |
| `std::text` | `SliceError` | OutOfBounds / NotCharBoundary variants |
| `std::text` | `Utf8Error` | InvalidEncoding variant |
| `std::time` | `Duration` | Dedicated nanosecond constructor, from_nanos/from_millis/from_secs, read as_nanos |
| `std` | `Result<T,E>`, `Option<T>` | Ordinary annotated enums, unit payloads and shared question propagation |
| `std::io::buffered`, `std::io::asyn::buffered` | `BufReader<E,T>`, `BufWriter<E,T>`, `BufferedError<E>` | Scoped stream access, read-ahead, short writes and explicit flush |
| `std::io` | `File`, `FileError`, `FileStats`, `FileMode`, `FilePerm`, `SeekFrom` | Bounded paths, sequential and positioned I/O, seek, metadata, sync, truncate, rename and delete |
| `std::sys::time` | `clock()`, `pause(nanos)` | POSIX monotonic nanoseconds and bounded blocking waits |
| `std::time` | `Instant` | now/after/elapsed/remaining using ordinary typed results |
| `std::time` | `Timer`, `sleep` | after/at, reusable read wait and blocking monotonic sleep |
| `std::net::http` | request, response, Request, Response, ParseError, framing limits | [Bounded HTTP/1 messages](../docs/stages/112-http-streams.md). Ok(Some) carries the stream, Ok(None) signals clean EOF and Err preserves the failure. |
| `std::net::tcp` | Listener, Connection, ReadHalf, WriteHalf, connect | [Blocking IPv4](../docs/stages/113-blocking-sockets.md), ephemeral ports, accept, peer addresses, stream I/O and scoped buffering |
| `std::net::udp` | Listener, Connection, ReadHalf, WriteHalf, connect | Addressed or connected datagrams, sender metadata, truncation and empty datagrams |
| `std::net::ipv4` | `Addr`, `SocketAddr`, `from_parts` | Network-order octet packing, numeric endpoints and decimal SocketAddr::parse |
| `std::net` | `SocketError`, `Datagram`, `datagram` | OS error codes, receive byte counts and decoded sender metadata |
| `std::sys::unix::native` | `stats`, `seek`, `close`, `sync_all`, `unsupported_permissions` | POSIX descriptor metadata, checked offsets/handles, close and sync contracts |
| `std::iter` | iter, Iter, Filter, Map, ScopedMap, Reduce | Scoped input, type-changing maps, scoped captures, empty reduction and collection |
| `std::Vector<T>` | new, len, capacity, is_empty, push, index, drop_last, clear | In-place construction, independent nested buffers and explicit destruction |
| `std::primitives` | eq, hash | Automatically loaded methods on integers, floats, bool, char and str |
| `std::collections` | HashMap, Pool, PoolError, A | Constrained keys, scalar values and collision chains, stable typed slots, Full before insertion and scoped reacquisition |
| `std` | String | Region-backed UTF-8 bytes, checked slicing and split |
| `std::text` | split, split_bytes, Split, StringSplit, byte_len, byte_at | Snapshot and scoped iterators, empty and trailing pieces, byte access |
| `std::babi` | start, spawn, spawn_blocking, shutdown | Schedule Futures with Babi |
| `std::thread` | spawn, run, run_with | Dedicated OS threads independent of async providers |
| `std::sync`, `std::sync::channel` | MutexState, Mutex, MutexGuard, Channel | Any send mutex target, thread-bound guards, integer channels with draining |
| `std::sync::asyn`, `std::sync::asyn::channel` | MutexState, Mutex, MutexGuard, Channel | Await lock acquisition, channel send and receive |
| `std::io::asyn`, `std::time::asyn` | File, Timer, sleep | Blocking work dispatched to a dedicated worker |
| `std::net::asyn` | tcp, udp | Loopback-tested async socket adapters |
| `std::env`, `std::runtime::metrics` | args, memory_stats | Checked UTF-8 argument reads and managed byte counters |
| `std::net::tls::openssl` | connect, accept, Connection | TLS 1.3, explicit trust and identity checks, scoped sockets |
| `std::encoding` | hex, binary, base64, der, pem | Caller-owned initialized output and explicit errors |
| `std::compression::gzip`, `std::compression::zstd` | Encoder, Decoder | Caller-owned staging and scratch through handles. See [streaming contracts](../docs/stages/110-stdlib-streams-and-keys.md). |
| `std::compression::zstd` | compress, decompress, compress_with_dictionary, decompress_with_dictionary, Params | Caller-owned initialized workspace of 36,864 u64 words for compression and 131,072 bytes for decoding |
| `std::compression::gzip` | decompress, compress, Params | Native decoding with CRC and size checks. Public encoding with a 36,864-word workspace and short workspace rejection |
| `std::crypto::aes` | cbc_encrypt_padded, cbc_decrypt_padded | AES-256-CBC, checked key and IV lengths, PKCS#7 padding |
| `std::crypto::pkcs8` | encrypt_der, decrypt_der, encrypt_pem, decrypt_pem | PBES2 with caller-bounded iteration count on input |
| `std::crypto::aes` | AES128GCM, AES256GCM, Tag | Detached authentication with initialized output and target-enabled AES and GHASH |
| `std::net::tls` | Certificate::from_message, context_range, der_range, extensions_range, server_key | Checked framing, signed trust acceptance and rejection. [Session I/O](../docs/stages/113-blocking-sockets.md) tested with private inputs only |
| `std::net::tls::keys` | Transcript, HKDF, traffic_secret, verify_finished | TLS 1.3 SHA-256 schedule through record keys and Finished |
| `std::net::tls::record` | encode_plaintext, decode_plaintext, read_record, write_record, RecordCipher | Bounded blocking streams and protected records with sticky failure |
| `std::crypto::sha256` | Sha256, digest, Digest, hmac, hmac_parts, hkdf_extract, hkdf_expand | Portable and target-enabled streaming, snapshots and bounded output |
| `std::crypto::sha512` | Sha384, Sha512, digest384, digest512 | Separate owned digests and shared compression |
| `std::crypto::sha384` | hmac, hkdf_extract, hkdf_expand | HMAC and HKDF with SHA-384 |
| `std::crypto::pbkdf2` | derive_sha256 | HMAC-SHA-256 output into initialized bytes |
| `std::crypto::sha3` | digest224/256/384/512, shake128/256 | SHA-3 streams and extendable output |
| `std::crypto::md5` | Md5, digest | Legacy checksum interoperability only |
| `std::crypto::random` | fill | OS entropy on Unix and Windows |
| `std::crypto::argon2id` | Params, derive | Caller supplies initialized blocks of 128 u64 words each. The standard fixture uses eight blocks. |
| `std::crypto::rsa` | public/private DER and PEM import and export | Parse and wrap canonical PKCS#1 syntax. Key arithmetic is outside this API |
| `std::crypto::p256` | spki_point_offset, PublicKey, SigningKey, EphemeralKey | Public DER and PEM, scalar sampling, unencrypted SEC1 and PKCS#8 import and export. Extended tests cover signatures and agreement. |
| `std::crypto::x509` | Certificate, PublicKey, validate_server_chain, validate_server_path | Parse v3, import SEC1, round-trip DER and PEM, validate signed paths and reject invalid paths. |
| `std::crypto::x509` | valid_dns_name | DNS syntax only |
| `std::sys::unix` | File | Open, read, write, positioned operations, metadata, sync, truncate, rename and delete |
| `std::sys::net` | PlatformSocket | TCP and UDP with automatic cleanup, Unix readiness and Windows completion ports |

Use the source directory explicitly while working from this checkout:

```sh
mkdir -p build
compiler=target/release/corboc
"$compiler" check stdlib/tests/vector.crb --stdlib-dir stdlib/src
"$compiler" build stdlib/tests/vector.crb --stdlib-dir stdlib/src -o build/vector
```

```corbo
use std::num::min_i64;
use std::time::Duration;

fn main() i64 {
    let delay = Duration::from_millis(5);
    if delay.as_nanos() != 5000000 { return 1; }
    return min_i64(7, 3);
}
```

Ordinary argument acquisitions and restitution apply. Scalar assignments copy;
there is no user Copy trait, reference type or mut qualifier. Duration conversion
overflow is a fatal checked-arithmetic failure. Clock native execution is tested
on the development macOS target and in x86_64 and aarch64 Linux containers. The Windows
x86-64 compatibility run uses MinGW and Wine. File creation with explicit
permissions requires a filesystem that can preserve the requested DACL.
Default file creation is checked separately. Timer/sleep use the shared finite repeated-result placement
proof, with native success and injected clock-failure coverage.
Primitive `[T]` queries `len(self: read) usize` and `capacity(self: read) usize`
are available. A derived range reports only its narrowed capacity.
The [Vector provider](../specs/STORAGE.md) constructs each item in its backing
region. For example, `points.push(x, y)` invokes the constructor of Point.
For a scalar, `v.push(n)` copies the value and keeps n available.
Raw sequence push and items with independent attachments still require
finite insertion evidence.
[Nested buffers](tests/vector_string.crb) keep their own regions.
[Pool access](tests/pool.crb) uses `pool.get(i)` on initialized indices.
The pool constructs the exclusive `A<T>` for you. It stays in the calling
scope. Ending it makes that same item available again, including its changes.

```corbo
let pool = Pool<Counter>::new();
pool.insert(40);
{
    let a = pool.get(0);
    a.bump();
}
let b = pool.get(0);
// b.value() is 41
```

Check `pool.next_slot()` before inserting to handle a full pool. Ending
an acquisition leaves length and capacity unchanged. `clear()` destroys
the stored items and resets length. Pool destruction cleans all remaining
items. Applications can implement different reuse policies with the same
[scope and storage contracts](../docs/stages/116-caller-scope.md).

## Acquiring one field

The [complete Batch example](tests/partial.crb) stores a `Vector<u8>` and
a status code together. In the async caller, a local Future acquires only the Vector.

```corbo
async fn fill(batch: Batch{bytes}) {
    yield;
    batch.bytes.push(42);
}
```

```corbo
let batch = Batch::new();
let pending = fill(batch);
batch.status = 1;
pending.await;
let byte = batch.bytes[0];
```

Creating the Future masks `bytes` immediately. An attempt to use that field
before completion fails ownership validation. The sibling `status` remains
available. Awaiting completion restores access to the updated Vector.

## Mapping iterator items

`map` consumes the previous stage and stores the mapper. Each call to
`next()` applies it to one item. For an iterator of `i64`, either form
below produces an iterator of `bool`. Choose one per source.

```corbo
let flags = it.map(|item: i64| { item == 2 });
```

```corbo
let flags = it.map<bool>(|item: i64| { item == 2 });
```

An explicit output must agree with the mapper. A subsequent map receives
the previous map's output. See the [native example](tests/iter_map.crb).
For a [capturing mapper](tests/iter_capture.crb), keep the closure in the
enclosing scope and use `it.map_scoped(Handle::new(callback))`.

## Babi

Babi is the async provider shipped with Corbo. Its name comes from Abidjan.
Use `.await` on the Future returned by an async call. Each caller that
waits this way must itself be async. At a synchronous entry point, launch
the outer job with Babi and join its handle.

```corbo
use std::babi;

async fn task() i64 {
    yield;
    return 40;
}

async fn application() i64 {
    let value = task().await;
    return value + 2;
}

fn main() i64 {
    let handle = babi::spawn(application());
    return handle.join();
}
```

An ordinary Future has no `join()` method. If an operation temporarily
acquires a local value, await it inside the task that owns the value.
See [local restitution](tests/executor.crb) and [channels](tests/async_sync.crb).
Shared services such as `std::runtime::metrics` keep their existing names.
Choose the provider at each call site. Babi starts lazily. Use `babi::start()`
to prepare workers early and `babi::shutdown()` once its jobs have finished.

```corbo
use std::babi;
use std::thread;

fn main() i64 {
    let a = babi::spawn({ yield; return 20; });
    let b = thread::spawn(|| { return 22; });
    let first = a.join();
    return first + b.join();
}
```

Use `babi::spawn_blocking` for blocking work and await its completion Future. A launch requires retained
send captures. Failure to launch stops the program. A consuming wait returns
the application's result directly. Dropping a spawned handle waits for
completion and discards the result, including errors. This can block scope
exit even in `main`. Signal long-running work to stop before its handle
goes out of scope. An unstarted local Future stays lazy.
See the [example provider](tests/providers.crb) and [technical guide](../docs/stages/121-async-execution.md).

## String storage

The String descriptor lives on the datastack. Its bytes occupy a dedicated
region on the same stack. The global `#(datastack:region_size=...)` sets
the default capacity. Override it at construction for a smaller buffer.

```corbo
#(stack_region:max_size=1K) {
    let text = String::new();
    text.push_str("é");
    // Two bytes initialized, 1024 bytes of capacity.
}
```

The override leaves existing strings unchanged. Exceeding capacity stops
execution. For a recoverable size check, compare the input byte length with
the remaining capacity before calling `push_str`.

[String ranges](tests/string_range.crb) use byte offsets. `text[0..2]` calls
`text.range(0, 2)` and returns a read-restricted String on the original bytes.
For `"éX"` this selects `"é"`. The result's length and capacity are both two.
Keep the first result in a named variable while taking a nested range.
Nested offsets start at the beginning of that result. Invalid bounds or a split
UTF-8 character stop execution. Use [slice](tests/text_owned.crb) for a
recoverable `Result<[u8], SliceError>`.

[String.split](tests/string_split.crb) returns a scoped `StringSplit` over the
original bytes. Each `next()` yields `Option<[u8]>`. Finish using a piece
before advancing. End the iterator's scope before using the source again.
This also works on a named String range. The iterator copies the separator.
For an independent snapshot use `std::text::split` on a `str` or
`std::text::split_bytes` on bytes. Both return `Split`.

## Removing the last Vector item

Check for an empty vector before computing the last index. Compute the index
first so the read of `v.len()` ends before `v.index(...)` acquires the vector.

```corbo
if !v.is_empty() {
    let pos = v.len() - 1;
    {
        let last := v.index(pos);
        // Use the item here. The acquisition ends at the closing brace.
    }
    v.drop_last();
}
```

`drop_last()` destroys the item in place and returns the new length. It
requires a nonempty vector with no active item acquisitions. Call it
directly if you only need to remove the item. To keep an independent value,
use [scalar assignment](tests/vector_drop_last.crb) or explicitly call
[`clone()`](tests/vector_cleanup.crb) on an object that implements it.

## Choosing blocking or asynchronous operations

Protect an existing value with `MutexState<T>::new(value)`. The constructor
temporarily acquires a `send T`. The state owns the lock and releases the
value when the state ends. A descriptor can be cloned even when `T` cannot.

```corbo
use std::sync::MutexState;

fn main() i64 {
    let value = 40;
    {
        let state = MutexState<i64>::new(value);
        let mutex = state.mutex();
        let peer = mutex.clone();
        let guard = peer.lock();
        let number := guard.deref();
        number += 2;
    }
    return value + 0;
}
```

For async code import `std::sync::asyn::MutexState` and write
`let guard = peer.lock().await;`. For structs, call methods directly on
the guard, as in `guard.increment()`. A live `:=` acquisition keeps its
guard unavailable until restitution. Guard cleanup unlocks automatically.
A blocking guard is `!send`. An async guard can span suspension.

Call `state.mutex()` once per acquisition. Use `mutex.clone()` for additional
descriptors. They can outlive that first descriptor within the same state
limit. All descriptors and guards must end before using the state again.
Only channels still use `endpoint()` and require integer payloads.
See the [blocking client](tests/sync.crb), [async client](tests/async_sync.crb)
and [module pairs](../docs/design/stdlib-async.md).

For files, import `std::io::File` or `std::io::asyn::File`. The async
type provides `File::open(path, mode).await` and `file.read(bytes).await`.
A caller can also transfer an existing open file to the async type with
`File::new(file)`. Raw descriptor constructors remain private.

## Reading and writing on one TCP connection

With a connected `std::net::asyn::tcp::Connection` and two byte buffers, create both
operations in an async body before awaiting either. The peer must send data for the read to finish.

```corbo
{
    let (reader, writer) = stream.split();
    let incoming = reader.read(input.data);
    let outgoing = writer.write(output.data);
    let sent = outgoing.await?;
    let received = incoming.await?;
}
```

Each operation returns `Result<usize,SocketError>`. A count may be shorter
than the buffer. Ending both halves restores the whole stream. Only the
connection closes the socket. See the [async client](tests/async_tcp_split.crb),
the [blocking client](tests/tcp_split.crb) with direct reads and writes,
and [ownership and storage rules](../docs/stages/122-partial-parameters-and-tcp.md).

## Buffered streams

The [blocking](src/io/buffered/buffered.crb) and
[async](src/io/asyn/buffered/buffered.crb) modules accept a
caller-created `Handle<T>`. Each reader or writer owns a 1 KiB window.
Call `flush()` before releasing a writer. Dropping a reader discards
read-ahead and restores the stream at its current position.

The installed modules preserve a failed operation as
`BufferedError::Stream(Result::Err(error))`. A stalled nonempty write
returns `BufferedError::WriteZero`. See the [file client](tests/buffered_file.crb) and
[Stage 109](../docs/stages/109-buffered-streams.md) for examples.

## Record streams and target instructions

Record I/O uses ordinary read and write constraints. For example,
`record::read_record<IoError,Reader>(source,wire)` reads one frame. It
leaves any subsequent frame in the stream. See [Stage 111](../docs/stages/111-stdlib-records-and-verification.md)
for failure semantics, target selection and certificate verification limits.

## Running the migration tests

```sh
cargo build --locked --release
compiler=target/release/corboc
cargo test --test packages
python3 stdlib/tests/run.py
python3 stdlib/tests/run.py partial
python3 stdlib/tests/run.py buffered_reader buffered_writer buffered_file async_buffered
python3 stdlib/tests/run.py iter iter_map iter_capture iter_owned cert_key cert_point
python3 stdlib/tests/run.py --compiler "$compiler" gzip_stream stream_limits zstd_stream
python3 stdlib/tests/run.py --compiler "$compiler" record_io protected_io flight cert_chain cert_issuer cert_policy tls_path
python3 stdlib/tests/run.py --compiler "$compiler" --cpu native sha256 stream hmac hkdf aes ghash gcm gcm256 cbc
python3 stdlib/tests/run.py hex base64 bits pem
python3 stdlib/tests/run.py private_scalar private_der private_pem key_errors nonce multiply_step
python3 stdlib/tests/run.py cert_der cert_pem path_rules http_limits http_body http_errors finished
python3 stdlib/tests/run.py http http_input http_fixed http_chunk http_outcomes zstd_frame
python3 stdlib/tests/run.py public_file public_file_errors
python3 stdlib/tests/run.py tcp tcp_split async_tcp_split udp buffered_tcp socket_errors platform_error tls_tcp session_tcp
python3 stdlib/tests/socket_cleanup.py
python3 stdlib/tests/run.py --compiler "$compiler" --extended
python3 stdlib/tests/inventory.py "$compiler"
python3 stdlib/tests/targets.py "$compiler"
python3 stdlib/tests/provider.py "$compiler"
sh stdlib/tests/linux.sh
```

The extended set adds scalar multiplication, agreement, signing, verification,
signed certificate trust and the TLS certificate message. Use `--run-timeout`
to change each executable's deadline. A build or execution timeout fails
the client. The private helpers and public API clients have separate names.

The inventory checks the ledger and loads applicable source modules in small
batches. To verify the original paths and source digest as well, append
`--reference /path/to/original/stdlib/src` to the inventory command. The
targets script emits C++ for 90 concrete Windows and Linux combinations.
The Linux runner needs Docker and supports `amd64` and `arm64`. It builds
offline and runs loopback in an isolated container.

The Windows runner uses the normal build command. On a native machine run
`python3 stdlib/tests/windows.py target/release/corboc.exe`. For compatibility
testing add `--cxx /absolute/path/to/mingw-wrapper --wine /path/to/wine64`.
Use a POSIX-thread MinGW toolchain with runtime DLLs available or link them
statically in the wrapper. The Wine set excludes the two strict ACL clients.

The provider runner needs OpenSSL, pkg-config, Python ssl and local loopback.
It creates temporary test credentials and checks both endpoints against an
independent peer. Build applications using this provider with
`--cxx "$PWD/stdlib/native/openssl-cxx"`. Set CORBO_CXX to select the underlying
compiler. Clients without that provider have no additional link requirement.

Errors are ordinary declared types. `?` propagates compatible failures; changes
of error type are written explicitly. Cumulative std::Error absorption and implicit
from conversion are deferred; [the design record](../docs/design/error-absorption.md)
retains the discussed representation and placement ideas.

The constant policy remains **provisional, to be challenged**. Rewritten files
retain their SPDX notices; [third-party notices](THIRD_PARTY_NOTICES.txt) are
preserved for the Zstandard adaptations.

## Primitive methods and map keys

With std configured, public primitive methods are available without imports.
The implementations are in [scalars.crb](src/primitives/scalars.crb) and
[str.crb](src/primitives/str.crb).

```corbo
use std::collections::HashMap;
#(datastack:region_size=4K)

fn main() {
    let a: usize = 7;
    let b: usize = 7;
    let equal = a.eq(b);
    let code = a.hash();

    let counts = HashMap<usize,i64>::new();
    counts.insert(a, 42);
    let found = counts.get(b);
}
```

A [custom key](tests/map_key.crb) defines public methods
`fn eq(self: read, other: read Self) bool` and `fn hash(self: read) usize`.
Equal keys must hash identically. Collisions are resolved by comparing keys.
Floating keys treat both signed zeros as equal and group NaNs together.
Text keys compare the bytes in the descriptor's bounds.

**Insertion retains the key and value.** Lookup reads the key. An equal key
replaces only the value and the incoming duplicate key is finalized.
The value types remain integers, bool and floats, with a copy returned by
`get`. Scalar keys work in loops. The compiler currently rejects creating
and retaining a fresh struct key on every iteration at the same insertion
site. See [the full contract](../docs/stages/117-primitive-extensions.md).
