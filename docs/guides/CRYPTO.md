# Crypto modules and TLS transport

[Source index](../STDLIB.md) · [Crypto modules](../../stdlib/src/crypto) · [TLS](../../stdlib/src/net/tls)

The source tree groups hash functions, authenticated encryption, key formats,
certificate processing and random bytes by module. The [library guide](../../stdlib/README.md)
lists the operations implemented for each algorithm. The [SHA-256 client](../../stdlib/tests/sha256.crb)
compares the output to known bytes. The RSA module handles encoded key formats.
Its API does not include RSA key arithmetic.

## Using the OpenSSL provider

The [OpenSSL adapter](../../stdlib/src/net/tls/openssl/openssl.crb) takes a scoped
Handle to a TCP connection. A client supplies the server name and trust input.
A server supplies the certificate and key. End the TLS connection before
using the underlying socket again. The provider needs OpenSSL development
files and pkg-config. Select the provided wrapper when linking that provider.

```sh
compiler=target/release/corboc
python3 stdlib/tests/provider.py "$compiler"
```

The runner uses Python SSL and local loopback. For your own program use
`--cxx "$PWD/stdlib/native/openssl-cxx"`. Other clients can use the normal
C++ toolchain. The [record client](../../stdlib/tests/record_io.crb) exercises
a different boundary from an authenticated network connection. See the
[verification report](../cycles/STDLIB_45B3684.md) for what was executed in
this import. Functional interoperability evidence does not establish a
security audit.
