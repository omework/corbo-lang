# Standard library migration ledger

## Scope and source snapshot

This ledger compares the installed library with the pre-migration
Corbo library of **107 Corbo files, 20,949 source lines**. The baseline
was a working tree. Its paths and content digest identify that snapshot.

This ledger accounts for the complete library: containers, allocation, iteration,
text, encoding, compression, cryptography, I/O, networking, environment, time,
synchronization and runtime interfaces. Copying an old file or rewriting its
signatures does not count as completion. A completed API must pass the shared
source-to-binary pipeline and have meaningful behavior tests.

From the repository root, run
`python3 stdlib/tests/inventory.py ../corboc-rs/target/release/corboc-rs`.
Adding `--reference /path/to/original/stdlib/src` also verifies the historical
digest if you have the pre-migration tree.

Source snapshot digest (paths in POSIX component order, each path and file
content followed by NUL)
`2d7c3161025793978c889424806582244e164c08315dc2c0b9a389d417138adc`.

SPDX notices are preserved on rewritten files. `THIRD_PARTY_NOTICES.txt` is
retained for the reference's Go Zstandard adaptations.

## Current integration

All 107 historical source files have a port or an explicit replacement in
the current model. This inventory measures module coverage. The original
reference-based APIs and the new contracts are not interchangeable. See
[Stage 115](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/docs/stages/115-stdlib-completion.md) for all review decisions,
limits and the distinction between public clients and internal fixtures.
[Stage 122](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/docs/stages/122-partial-parameters-and-tcp.md) covers the
restored partial input pipeline, TCP split, cleanup checks and target matrix.

| Evidence | Original files | Meaning |
| --- | ---: | --- |
| Complete | 7 | Previously completed shared modules and declarations |
| Native | 92 | Implemented behavior exercised by native clients, including internal helper fixtures where marked |
| Windows | 8 | Windows implementation emitted for both targets. Execution evidence varies by operation |
| Total | 107 | Every reference file is accounted for below |

The [native clients](tests/run.py) exercise the normal compiler and runtime.
The [module inventory](tests/inventory.py) builds consuming programs through
C++ emission in small batches on macOS, Linux and Windows. The separate
[target matrix](tests/targets.py) checks concrete uses on both supported
architectures. [Linux](tests/linux.sh) and [Windows](tests/windows.py)
execution remain separate checks. Wine can run the x86-64 completion-port,
socket, synchronization, timer, random and default file clients. It cannot
reproduce the protected file ACL required by the explicit-mode clients.
Native Windows permission verification remains a platform test requirement.

### Public API replacements

| Historical entry | Current usage |
| --- | --- |
| StringValue, VectorValue and BoundedString | Use `std::String` and `std::Vector<T>`. Configure the backing region at construction. Use `as_bytes()` for bounded read access or `range()` for a narrowed String. |
| Vector pop | Acquire the last item, end that acquisition and call `drop_last()`. Clone an object explicitly if it must survive removal. |
| Pool, PoolError and HashMap at the root | Import from `std::collections`. Pool slots survive the end of a scoped A. |
| Separate async File, socket, mutex and channel types | Pass the same owner to the operations in the corresponding `asyn` module. See [files](tests/async_file.crb), [TCP](tests/async_tcp.crb), [UDP](tests/async_udp.crb) and [synchronization](tests/async_sync.crb). |
| Async TCP connection split | Acquire both halves with [connection.split()](tests/tcp_split.crb). Each half drives its own operation on the original socket. |
| MutexGuard ref and mut_ref | Use `get()` and `set(value)` while the guard owns access. The current payloads are integers. |
| SendError carrying an unsent item | Sending reads the integer. The caller keeps its value on both success and `ChannelError::Closed`. |
| Individual HTTP Header values | `Headers.name(i)` and `Headers.value(i)` return bounded byte selections. |
| Client and server handshake helpers | `std::net::tls::openssl::connect` and `accept` provide authenticated sessions with explicit trust or certificate inputs. |
| Sha3_224, Sha3_256, Sha3_384 and Sha3_512 | Use Sha3x224, Sha3x256, Sha3x384 and Sha3x512 in `std::crypto::sha3`. |

### Decisions for review

- Construct Vector and Pool items directly at a checked byte offset. Allocate
  independent backing regions for nested scalar sequences. Access the last
  item separately and end its acquisition before calling `drop_last()`.
  `pool.get(i)` returns a caller-scoped A. Ending A restores the item
  with its contents intact. Check capacity with `next_slot()` before
  insertion. Only clear and pool destruction finalize stored items.
- Keep maps scalar-valued and synchronization payloads integer-valued.
  [Primitive extensions](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/docs/stages/117-primitive-extensions.md) let
  primitive and user-defined keys satisfy the same method requirements.
  Pool, A and HashMap are ordinary types under std::collections. No hidden
  native type bindings or implicit object duplication.
- [String.range](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/docs/stages/118-narrow.md) returns String over the same
  bytes and traps on invalid UTF-8 boundaries. String.slice retains its
  recoverable byte result. [String.split](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/docs/stages/119-string-split.md)
  now returns `scope StringSplit` over the original bytes. The standalone
  split functions still return `Split` with an owned snapshot.
- Removed `BoundedString` and `BoundedStringError`. The original inline
  array kept text on the stack before datastack regions existed. Ordinary
  [String storage](README.md#string-storage) now provides that placement.
  Callers that need recoverable rejection must check the input byte length
  before clearing or appending to a String.
- [Iterator mapping](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/docs/stages/120-iterator-map.md) infers the output
  from the mapper. Replace `map_into(Into<U>::new(), f)` with `map(f)` or
  `map<U>(f)`. Remove the marker argument from `map_scoped` too. A scoped
  Handle still carries the capturing mapper.
- For local async execution use `task().join()` or `task(input).join()`.
  Remove the old block-on or Babi run wrapper and any unused executor import.
  A local wait returns the declared result and permits non-send state.
  Call `babi::spawn(job())` or `babi::spawn_blocking({ return work(); })`
  directly. Use `thread::spawn(work)` for a dedicated OS thread. Both acquire
  retained send work. Join for the declared result. Launch failure is fatal.
  Dropping the handle permits independent execution until the program exits.
  Occupied counts now include initialized payloads, excluding unused capacity.
- The optional OpenSSL provider handles authenticated TLS. Pure Corbo codec
  and record clients have independent coverage. The positive signed trust
  path, key export, signing, verification and agreement clients now run.
- Keep explicitly typed errors. Automatic absorption and implicit from
  remain deferred. The constant policy remains **provisional, to be challenged**.

### Earlier evidence

The [initial migration](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/docs/stages/107-stdlib-migration.md),
[scoped handles](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/docs/stages/108-scoped-handles.md),
[buffered streams](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/docs/stages/109-buffered-streams.md),
[streaming codecs](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/docs/stages/110-stdlib-streams-and-keys.md),
[record tests](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/docs/stages/111-stdlib-records-and-verification.md),
[HTTP](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/docs/stages/112-http-streams.md),
[sockets](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/docs/stages/113-blocking-sockets.md) and
[storage providers](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/docs/stages/114-storage-providers.md) preserve
the intermediate limitations. See the [issue ledger](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/docs/ISSUES.md)
for fixes and decisions. Raw sequence transfer and provider construction
retain separate contracts. [Old reproducers](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/docs/reproducers/std-freeze/README.md)
document the original failures.

## File inventory

Markers below are a lexical inventory, not semantic analysis. `refs` includes
old `&` spellings; arrays/casts require deliberate rewrites or an approved API.
The second column names the current implementation or the evidence for its replacement.

| Reference group | Files |
| --- | ---: |
| bytes | 1 |
| collections | 3 |
| compression | 13 |
| crypto | 33 |
| encoding | 6 |
| env | 1 |
| io | 5 |
| iter | 1 |
| net | 14 |
| num | 1 |
| runtime | 1 |
| sync | 4 |
| sys | 19 |
| text | 3 |
| time | 2 |

| Reference path under src/ | Migration status | Old forms to address |
| --- | --- | --- |
| `bytes/content_eq.crb` | Complete — `src/bytes/content_eq.crb`, actual-source native regression | ordinary read contracts and checked scalar indexing |
| `collections/string_value.crb` | Native — region-backed String, byte ranges and splitting in src/string.crb | native C++, refs, fixed arrays |
| `collections/vector_value.crb` | Native — Vector storage provider, repeated construction, index, drop_last and clear | native C++, refs |
| `collections.crb` | Native — Vector and String at root, HashMap, Pool, PoolError and scoped A in std::collections | refs, fixed arrays |
| `compression/gzip/entropy.crb` | Native — bounded Huffman lengths, canonical codes and dynamic selection | refs, fixed arrays, casts |
| `compression/gzip/gzip.crb` | Native — stored, fixed and dynamic coding, full default workspace, STD-030 timing limit | refs, fixed arrays, casts |
| `compression/gzip/stream.crb` | Native — scoped encoder and decoder, concatenated members, CRC rejection and reset | refs, casts |
| `compression/zstd/bits.crb` | Native private readers, normalized counts and FSE table construction | refs, fixed arrays, casts |
| `compression/zstd/checksum.crb` | Native private XXH64 checks | refs, casts |
| `compression/zstd/dictionary.crb` | Native private raw and formatted dictionary decoder, history hashing | refs, fixed arrays, casts |
| `compression/zstd/encode.crb` | Native — public LZ77 frame, checksum and raw dictionary encoding | refs, fixed arrays, casts |
| `compression/zstd/entropy.crb` | Native — one- and four-stream literal encoding, jump lengths and output bounds | refs, fixed arrays, casts |
| `compression/zstd/frame.crb` | Native — full envelope scanner, prefix, checksum extent, skippable and multi-block checks | refs, casts |
| `compression/zstd/huffman.crb` | Native private literal and Huffman readers, direct and compressed weights | refs, fixed arrays, casts |
| `compression/zstd/stream.crb` | Native — scoped encoder and decoder, backpressure, frame budgets and reset | refs, casts |
| `compression/zstd/tables.crb` | Native — all three predefined FSE tables | refs, fixed arrays |
| `compression/zstd/zstd.crb` | Native — public compression and decompression, raw dictionary, sequence reuse and concatenated frames | refs, fixed arrays, casts |
| `crypto/aes/aes.crb` | Native portable AES-128 and AES-256 block vectors | refs, fixed arrays, casts |
| `crypto/aes/cbc.crb` | Native — AES-256-CBC with padding, rejection and output clearing | refs, fixed arrays, casts |
| `crypto/aes/gcm.crb` | Native AES-128-GCM seal/open and AES-256-GCM seal | refs, fixed arrays, casts |
| `crypto/aes/ghash.crb` | Native portable GHASH | refs, fixed arrays, casts |
| `crypto/aes/hardware.crb` | Native — arm64 AES and carry-less multiplication, x86_64 C++ syntax checked | native asm, refs, fixed arrays |
| `crypto/argon2id/argon2id.crb` | Native — single lane and pass, minimal workspace, slow execution in STD-032 | refs, fixed arrays, casts |
| `crypto/argon2id/blake2b.crb` | Native private unkeyed BLAKE2b, two output sizes and multiblock input | refs, fixed arrays, casts |
| `crypto/md5/md5.crb` | Native — legacy checksum and streaming | refs, fixed arrays, casts |
| `crypto/p256/der.crb` | Native private canonical signature framing | refs, fixed arrays, casts |
| `crypto/p256/key_der.crb` | Native — public and private DER and PEM import and export, including SEC1 and PKCS#8 | refs, fixed arrays, casts |
| `crypto/p256/p256.crb` | Native — public key, signing and agreement vectors | refs, fixed arrays, casts |
| `crypto/p256/point.crb` | Native — point and full scalar multiplication clients | refs, fixed arrays, casts |
| `crypto/p256/signature.crb` | Native — sign and ecdsa clients, including rejection cases | refs, fixed arrays, casts |
| `crypto/p256/words.crb` | Native — field and order operations exercised by full signing and verification | refs, fixed arrays, casts |
| `crypto/pbkdf2/pbkdf2.crb` | Native — SHA-256, two rounds and partial second block | refs, fixed arrays, casts |
| `crypto/pkcs8/pkcs8.crb` | Native — PBES2 DER and PEM round trips, iteration limit and malformed envelopes | refs, fixed arrays, casts |
| `crypto/random/random.crb` | Native Unix fill, Windows checked | refs |
| `crypto/rsa/rsa.crb` | Native — public and private PKCS#1, SPKI, PrivateKeyInfo, wrapped and traditional PEM | refs, fixed arrays, casts |
| `crypto/sha256/compression.crb` | Native portable rolling schedule | refs, fixed arrays, casts |
| `crypto/sha256/hardware.crb` | Native — arm64 SHA2 with portable override, x86_64 C++ syntax checked | native asm, refs, fixed arrays |
| `crypto/sha256/hkdf.crb` | Native — extract and expand, RFC 5869 case 1 | refs, fixed arrays, casts |
| `crypto/sha256/hmac.crb` | Native — hmac and hmac_parts | refs, fixed arrays |
| `crypto/sha256/sha256.crb` | Native — digest, streaming, snapshot, owned Digest | refs, fixed arrays, casts |
| `crypto/sha3/permutation.crb` | Native — Keccak-f shared by all rates | refs, fixed arrays |
| `crypto/sha3/sha3.crb` | Native — SHA3-224, 256, 384 and 512 | refs, fixed arrays, casts |
| `crypto/sha3/shake.crb` | Native — SHAKE128 and SHAKE256 | refs |
| `crypto/sha384/hkdf.crb` | Native — complete extract and two-block expansion | refs, fixed arrays |
| `crypto/sha384/hmac.crb` | Native — HMAC via extract and expand | refs, fixed arrays |
| `crypto/sha512/compression.crb` | Native — rolling 80-round schedule | refs, fixed arrays, casts |
| `crypto/sha512/sha512.crb` | Native — Sha384 and Sha512, owned digests | refs, fixed arrays, casts |
| `crypto/x509/certificate.crb` | Native — signed trust path, identity, time, usage, framing and invalid path checks | refs, fixed arrays, casts |
| `crypto/x509/extensions.crb` | Native private extension parsing, SAN and usage checks | refs, fixed arrays, casts |
| `crypto/x509/identity.crb` | Native — DNS syntax, wildcard matching and validity dates | refs, casts |
| `encoding/base64/base64.crb` | Native — encode, decode and decode_wrapped | refs, fixed arrays |
| `encoding/binary/binary.crb` | Native — integer, boolean and float prefixes | refs, casts |
| `encoding/binary/orders.crb` | Native — BigEndian, LittleEndian and NativeEndian | refs |
| `encoding/der/der.crb` | Native — bounds, canonical forms and serialization helpers | refs, casts |
| `encoding/hex/hex.crb` | Native — original full client | refs, casts |
| `encoding/pem/pem.crb` | Native — wrapping, label and payload validation | refs, fixed arrays, casts |
| `env/args.crb` | Native — process arguments, UTF-8 validation and bounded reads | refs |
| `io/asyn/buffered/buffered.crb` | Native — STD-046 | Handle, owned window, typed errors |
| `io/asyn/file.crb` | Native — worker-backed creation, descriptor operations and deletion | refs, casts |
| `io/buffered/buffered.crb` | Native — STD-046 | Handle, owned window, typed errors |
| `io/file.crb` | Native — bounded public File, typed failures, positioned and sequential I/O, metadata and path operations (STD-031) | refs, fixed arrays, casts |
| `io/options.crb` | Complete — `src/io/options.crb` | ordinary ownership and public methods |
| `iter/iter.crb` | Native — scoped Iter, Filter, Map, ScopedMap, Reduce and Collect | refs, casts |
| `net/asyn/tcp/socket.crb` | Native — loopback connect, accept, split read/write and whole-connection reuse | refs |
| `net/asyn/udp/socket.crb` | Native — loopback send and receive | refs |
| `net/http/http.crb` | Native — [bounded request and response streams](https://github.com/omework/corboc-rs/blob/45b3684801b8558a8dec37d77bf64a443848b780/docs/stages/112-http-streams.md), raw fields, trailers and restitution tested natively. Public factories preserve Some, clean EOF and typed failures (STD-054, STD-056) | refs, fixed arrays, casts |
| `net/ipv4/address.crb` | Native — numeric endpoints and SocketAddr::parse | numeric native conversions visible in std |
| `net/socket.crb` | Complete — src/net/socket.crb | ordinary error payloads, metadata, checked native scalar conversions |
| `net/tcp/socket.crb` | Native — blocking loopback, endpoint metadata, typed setup errors and port reuse (STD-058) | refs |
| `net/tls/codec.crb` | Native — certificate framing, positive server_key and rejection fixtures | refs, fixed arrays, casts |
| `net/tls/handshake.crb` | Native — transcript, Finished and protected records, live negotiation via OpenSSL | refs, fixed arrays, casts |
| `net/tls/keys/keys.crb` | Native — transcript, HKDF schedule, record keys and Finished verification | refs, fixed arrays, casts |
| `net/tls/openssl/connection.crb` | Native — scoped TLS stream I/O and cleanup | refs, casts |
| `net/tls/openssl/openssl.crb` | Native — client and server TLS, host and trust rejection with independent peer | native asm, refs |
| `net/tls/record/record.crb` | Native — plaintext and protected streams, authenticated closure over TCP | refs, fixed arrays, casts |
| `net/tls/transport.crb` | Native — generic streams, cleartext fragmentation and coalesced protected messages. TCP record I/O verified independently | refs, casts |
| `net/udp/socket.crb` | Native — blocking loopback, endpoint metadata, typed setup errors and port reuse (STD-058) | refs |
| `num/min.crb` | Complete — `src/num/min.crb` | ordinary syntax rewrite |
| `runtime/metrics/metrics.crb` | Native — managed capacity, committed pages and live initialized bytes | native C++, refs |
| `sync/asyn/channel/channel.crb` | Native — worker send and receive | native C++, refs |
| `sync/asyn/mutex.crb` | Native — worker acquisition and guard cleanup | native C++, refs, casts |
| `sync/channel/channel.crb` | Native — integer FIFO, explicit endpoints, drain and close | native C++, refs |
| `sync/mutex.crb` | Native — integer gate, cross-worker guards and cleanup | native C++, refs, casts |
| `sys/file.crb` | Native — valid_file_path | refs |
| `sys/net/asyn/iocp.crb` | Windows — receive timeout and cancellation with another receive | native asm, refs, fixed arrays, casts |
| `sys/net/asyn/socket.crb` | Native — receive, worker wake and restitution | refs, fixed arrays, casts |
| `sys/net/reactor/iocp.crb` | Windows — completion port association and cancellation drain | native asm, refs |
| `sys/net/reactor/queue.crb` | Native — kqueue and epoll readiness with waiting parent notification | native asm |
| `sys/net/socket.crb` | Native — Unix PlatformSocket TCP and UDP, Windows checked | refs, fixed arrays, casts |
| `sys/time/time.crb` | Native POSIX clock and pause, Windows checked | native boundary rewrite |
| `sys/unix/file.crb` | Native — File descriptor owner, permissions and operations | refs, casts |
| `sys/unix/linux/x86_64/file.crb` | Native Linux x86_64 and aarch64 via shared POSIX file module | native asm, refs |
| `sys/unix/linux/x86_64/socket/abi.crb` | Native Linux x86_64 and aarch64 via shared POSIX socket module | native asm, refs, casts |
| `sys/unix/native/file.crb` | Native — POSIX paths, buffers, offsets, metadata and sync | visible native C++ scalar ABI |
| `sys/unix/native/socket/abi.crb` | Native — POSIX endpoints and byte transfers | native asm, refs, casts |
| `sys/unix/random/random.crb` | Native — bounded getentropy chunks | native asm, refs |
| `sys/win/file.crb` | Windows x86_64 and aarch64 checked, sequential and positioned handles | refs |
| `sys/win/native/file.crb` | Windows checked — Win32 byte transfers, metadata and path operations | native asm, refs, fixed arrays |
| `sys/win/native/file_security.crb` | Windows checked — requested permissions and opened descriptor comparison | native asm, refs, fixed arrays |
| `sys/win/native/positioned.crb` | Windows checked — OVERLAPPED companion and per-operation event | native asm, refs |
| `sys/win/native/socket/abi.crb` | Windows — Winsock TCP and UDP and IOCP receive | native asm, refs, casts |
| `sys/win/random/random.crb` | Windows x86_64 and aarch64 checked | native asm, refs |
| `text/slice_error.crb` | Complete — `src/text/slice_error.crb` | ordinary syntax rewrite |
| `text/split.crb` | Native — public literal and owned-string split, UTF-8 boundaries and empty pieces | refs |
| `text/utf8.crb` | Complete — `src/text/utf8.crb` | ordinary syntax rewrite |
| `time/asyn/asyn.crb` | Native — lazy Timer and sleep with blocking offload | refs, casts |
| `time/time.crb` | Complete — Duration, Instant, Timer and sleep installed | current contracts, shared repeated-result storage |
