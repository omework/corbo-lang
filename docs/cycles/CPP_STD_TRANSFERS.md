# C++ transfer tests for std

[Run the tests](../../scripts/test_cpp_transfers.py) · [Native scopes](../stages/131-native-scopes.md) · [Interop specification](../../specs/CPP_INTEROP.md)

## What this measures

Can native code read an existing Corbo value? Can it construct a new
value in storage that survives the native block, and can Corbo then
use and destroy that value? These are independent tests. Receiving a
non-null address alone does not count as reading an input.

The C++17 header probe also checks the public surface. It includes
`corbo/runtime.hpp` and `corbo/sync.hpp`, checks that `Runtime`,
`Reservation` and `Attachment` resolve, and tries both flat and
module-qualified names under `corbo::` for every public struct and enum
in the std source index. A resolving name would need further checks
for its constructors, representation and semantics. No such name
resolved in this run. For example, the SDK cannot yet compile
`runtime.create<corbo::Vector<uint8_t>>()`. A `corbo_sync::Channel`
is an implementation resource used by the Corbo channel descriptor.

## Reproduce

Use the repository root, a 64-bit little-endian host, Clang and Python
3.9 or later. Set the same SDK environment as a native Corbo build.
The harness takes an empty directory and retains the actual clients,
compiler logs, execution logs, header probe and per-type results there.

```sh
cargo build --locked --release --bin corboc
out=$(mktemp -d)
python3 scripts/test_cpp_transfers.py "$out" --jobs 4
cat "$out/results.tsv"
```

Set `--require-all` to fail on missing directions, untested types or
inactive platforms as well as native test failures. An ordinary run
fails on any client build or execution failure or unexpected header
probe error. The type inventory is regenerated each run. Generic names
count once with a representative concrete instantiation. The two
platform declarations of `std::io::File` count once. This inventory
excludes private types, compiler primitives, functions and aliases.

## Storage and lifetime

Each client goes through `corboc build`. It checks the concrete type's
`SIZE` and `ALIGN` before using its fixture's ABI offsets. Corbo supplies
an input and an empty destination `Vector<T>`. Under `unchecked`, the
C++ block reads the input supplied by `addrof`, prepares the next slot,
writes the new value and publishes the initialized extent last.
The internal helpers are available inside generated translation units.
There is no standalone C++ implementation of the std type here.

For growing components the test attaches a distinct child reservation
to the new slot. Strings copy bytes. Streaming workspaces receive
independent regions. No input descriptor is copied into the output.
After leaving both native and unchecked scopes a typed Corbo function
acquires the item, checks it, and ends its acquisition. The client
uses `drop_last()` or ordinary scope cleanup for individually tracked
items. It exits with 42 only after its checks succeed.

- Enum checks sample a variant pair or the sole variant. Payload cases
  include `None` to `Some(42)` and `Ok(17)` to `Err(42)`. Extraction in a
  typed helper avoids the inline projected-item diagnostic E0413.
- The collection checks include growing the returned vector and
  inserting and reading an entry in the returned map. Opaque numeric
  records without public getters are re-exported after typed acquisition
  to inspect selected fields. The digest fixtures check known bytes.
  These tests do not establish correctness of the underlying algorithms.
- The Unix file input is checked against the test file by device and
  inode. Every file output uses a fresh open and checks for `EBADF`
  after cleanup. Channel tests retain one native observer, check closure
  and a single remaining owner after Corbo cleanup, then release it.

## Limits observed

The invocation's workspace can differ from an input's home stack.
Importing an async input pointer against the current workspace failed
with `unknown bounded component link`. A fixed input can be read through
the supplied pointer within its known extent. Region probes here use
local descriptors with a known home.

An outer record's first word is insufficient to resolve a bound inner
component. In these fixtures the first word of the two outer file
wrappers and the async channel was zero. Treating zero as a valid file
descriptor could silently test stdin. Those clients exercise only
construction, typed recovery and cleanup. An inbound test needs the
actual resolved inner binding. Never dereference a guessed handle.

No fixture manufactures scoped owners, active guards, closures, sockets
or verified credentials from invented bits. A dash in the inventory
means no executable test was established for that direction. It does
not prove a type cannot be supported.

## macOS arm64 results

The release compiler built and ran 86 independent clients. C++ created
86 values that Corbo recovered. Of those, 83 also verified an input
created in Corbo. There were 63 additional active names without a
native client and two Windows-only names. The table counts a generic
declaration once regardless of how many instantiations exist.

| Public type | Corbo → C++ | C++ → Corbo |
| --- | --- | --- |
| `std::Handle` | — | — |
| `std::Option` | pass | pass |
| `std::Result` | pass | pass |
| `std::String` | pass | pass |
| `std::Vector` | pass | pass |
| `std::array::ArrayIter` | — | — |
| `std::collections::A` | — | — |
| `std::collections::HashMap` | pass | pass |
| `std::collections::Pool` | pass | pass |
| `std::collections::PoolError` | pass | pass |
| `std::compression::gzip::Decoder` | — | — |
| `std::compression::gzip::Encoder` | — | — |
| `std::compression::gzip::Error` | pass | pass |
| `std::compression::gzip::Params` | pass | pass |
| `std::compression::stream::Cursor` | pass | pass |
| `std::compression::zstd::Decoder` | — | — |
| `std::compression::zstd::Encoder` | — | — |
| `std::compression::zstd::Error` | pass | pass |
| `std::compression::zstd::Params` | pass | pass |
| `std::crypto::aes::AES128GCM` | — | — |
| `std::crypto::aes::AES256GCM` | — | — |
| `std::crypto::aes::CbcError` | pass | pass |
| `std::crypto::aes::Error` | pass | pass |
| `std::crypto::aes::Tag` | — | — |
| `std::crypto::argon2id::Error` | pass | pass |
| `std::crypto::argon2id::Params` | pass | pass |
| `std::crypto::md5::Digest` | pass | pass |
| `std::crypto::md5::Md5` | pass | pass |
| `std::crypto::p256::EncodedPoint` | — | — |
| `std::crypto::p256::EphemeralKey` | — | — |
| `std::crypto::p256::Error` | pass | pass |
| `std::crypto::p256::PublicKey` | — | — |
| `std::crypto::p256::SigningKey` | — | — |
| `std::crypto::pbkdf2::Error` | pass | pass |
| `std::crypto::pkcs8::Error` | pass | pass |
| `std::crypto::random::RandomError` | pass | pass |
| `std::crypto::rsa::Error` | pass | pass |
| `std::crypto::sha256::Digest` | pass | pass |
| `std::crypto::sha256::HashError` | pass | pass |
| `std::crypto::sha256::KdfError` | pass | pass |
| `std::crypto::sha256::Sha256` | pass | pass |
| `std::crypto::sha384::KdfError` | pass | pass |
| `std::crypto::sha3::Digest224` | pass | pass |
| `std::crypto::sha3::Digest256` | pass | pass |
| `std::crypto::sha3::Digest384` | pass | pass |
| `std::crypto::sha3::Digest512` | pass | pass |
| `std::crypto::sha3::Sha3x224` | pass | pass |
| `std::crypto::sha3::Sha3x256` | pass | pass |
| `std::crypto::sha3::Sha3x384` | pass | pass |
| `std::crypto::sha3::Sha3x512` | pass | pass |
| `std::crypto::sha512::Digest384` | pass | pass |
| `std::crypto::sha512::Digest512` | pass | pass |
| `std::crypto::sha512::HashError` | pass | pass |
| `std::crypto::sha512::Sha384` | pass | pass |
| `std::crypto::sha512::Sha512` | pass | pass |
| `std::crypto::x509::Certificate` | — | — |
| `std::crypto::x509::CertificateError` | pass | pass |
| `std::crypto::x509::PublicKey` | — | — |
| `std::encoding::base64::Error` | pass | pass |
| `std::encoding::binary::BigEndian` | — | — |
| `std::encoding::binary::Error` | pass | pass |
| `std::encoding::binary::LittleEndian` | — | — |
| `std::encoding::binary::NativeEndian` | — | — |
| `std::encoding::der::Der` | pass | pass |
| `std::encoding::hex::Error` | pass | pass |
| `std::encoding::pem::Error` | pass | pass |
| `std::env::Args` | pass | pass |
| `std::env::ArgsError` | pass | pass |
| `std::io::File` | — | pass |
| `std::io::FileError` | pass | pass |
| `std::io::FileMode` | — | — |
| `std::io::FilePerm` | pass | pass |
| `std::io::FileStats` | pass | pass |
| `std::io::SeekFrom` | pass | pass |
| `std::io::asyn::File` | — | pass |
| `std::io::asyn::buffered::BufReader` | — | — |
| `std::io::asyn::buffered::BufWriter` | — | — |
| `std::io::asyn::buffered::BufferedError` | pass | pass |
| `std::io::buffered::BufReader` | — | — |
| `std::io::buffered::BufWriter` | — | — |
| `std::io::buffered::BufferedError` | pass | pass |
| `std::io::window::Window` | pass | pass |
| `std::iter::Filter` | — | — |
| `std::iter::Iter` | — | — |
| `std::iter::Map` | — | — |
| `std::iter::Reduce` | — | — |
| `std::iter::ScopedMap` | — | — |
| `std::net::Datagram` | pass | pass |
| `std::net::SocketError` | pass | pass |
| `std::net::asyn::tcp::Connection` | — | — |
| `std::net::asyn::tcp::Listener` | — | — |
| `std::net::asyn::tcp::ReadHalf` | — | — |
| `std::net::asyn::tcp::WriteHalf` | — | — |
| `std::net::asyn::udp::Connection` | — | — |
| `std::net::asyn::udp::Listener` | — | — |
| `std::net::http::BodyReader` | — | — |
| `std::net::http::Headers` | pass | pass |
| `std::net::http::ParseError` | pass | pass |
| `std::net::http::Request` | — | — |
| `std::net::http::Response` | — | — |
| `std::net::http::Version` | pass | pass |
| `std::net::ipv4::Addr` | pass | pass |
| `std::net::ipv4::ParseError` | pass | pass |
| `std::net::ipv4::SocketAddr` | pass | pass |
| `std::net::tcp::Connection` | — | — |
| `std::net::tcp::Listener` | — | — |
| `std::net::tcp::ReadHalf` | — | — |
| `std::net::tcp::WriteHalf` | — | — |
| `std::net::tls::Certificate` | — | — |
| `std::net::tls::HandshakeError` | pass | pass |
| `std::net::tls::Session` | — | — |
| `std::net::tls::keys::KeyError` | pass | pass |
| `std::net::tls::keys::RecordIv` | — | — |
| `std::net::tls::keys::RecordKey` | — | — |
| `std::net::tls::keys::Secret` | — | — |
| `std::net::tls::keys::Traffic` | pass | pass |
| `std::net::tls::keys::Transcript` | pass | pass |
| `std::net::tls::openssl::Connection` | — | — |
| `std::net::tls::openssl::TlsError` | pass | pass |
| `std::net::tls::record::Error` | pass | pass |
| `std::net::tls::record::Record` | — | — |
| `std::net::tls::record::RecordCipher` | — | — |
| `std::net::udp::Connection` | — | — |
| `std::net::udp::Listener` | — | — |
| `std::runtime::metrics::MemoryStats` | pass | pass |
| `std::sync::Mutex` | — | — |
| `std::sync::MutexGuard` | — | — |
| `std::sync::MutexState` | — | — |
| `std::sync::asyn::Mutex` | — | — |
| `std::sync::asyn::MutexGuard` | — | — |
| `std::sync::asyn::MutexState` | — | — |
| `std::sync::asyn::channel::Channel` | — | pass |
| `std::sync::channel::Channel` | pass | pass |
| `std::sync::channel::ChannelError` | pass | pass |
| `std::sys::net::PlatformSocket` | — | — |
| `std::sys::net::SocketSetup` | pass | pass |
| `std::sys::net::asyn::PlatformSocket` | — | — |
| `std::sys::unix::File` | pass | pass |
| `std::sys::unix::FileError` | pass | pass |
| `std::sys::win::File` | Windows | Windows |
| `std::sys::win::FileError` | Windows | Windows |
| `std::text::SliceError` | pass | pass |
| `std::text::Split` | — | — |
| `std::text::SplitState` | — | — |
| `std::text::StringSplit` | — | — |
| `std::text::Utf8Error` | pass | pass |
| `std::time::Duration` | pass | pass |
| `std::time::Error` | pass | pass |
| `std::time::Instant` | pass | pass |
| `std::time::Timer` | pass | pass |
| `std::time::asyn::Timer` | pass | pass |
