#!/bin/sh
# SPDX-License-Identifier: MIT OR Apache-2.0
# Run a native Linux build per architecture. Source, runtime and compiler
# inputs are read-only. Loopback is available without an external network.
set -eu
cd "$(dirname "$0")/../.."
compiler=${CORBOC_SOURCE_ROOT:-"$PWD/../corboc-rs"}
compiler=$(cd "$compiler" && pwd)
if [ "$#" -eq 0 ]; then
    set -- amd64 arm64
fi
# Stage locked Rust dependencies on the host. The test container stays offline.
deps=$(mktemp -d)
trap 'rm -rf "$deps"' EXIT
(cd "$deps" && cargo vendor --locked --manifest-path "$compiler/Cargo.toml" vendor >config.toml)
for arch do
    case "$arch" in
        amd64|arm64) ;;
        *) echo "Unsupported Linux architecture $arch" >&2; exit 2 ;;
    esac
    docker run --rm --platform "linux/$arch" --network none --read-only \
        --tmpfs /tmp:exec,size=3g \
        -v "$deps/vendor:/work/vendor:ro" -v "$deps/config.toml:/work/.cargo/config.toml:ro" \
        -v "$compiler/src:/work/src:ro" -v "$PWD/stdlib:/work/stdlib:ro" \
        -v "$compiler/Cargo.toml:/work/Cargo.toml:ro" -v "$compiler/Cargo.lock:/work/Cargo.lock:ro" \
        -w /work rust:1.99.0-bookworm sh -ec '
            uname -m
            rustc -V
            g++ --version | head -1
            cargo build --locked --offline --target-dir /tmp/probe
            python3 stdlib/tests/run.py --compiler /tmp/probe/debug/corboc \
                clock random files public_file public_file_errors sockets reactor \
                tcp tcp_split partial udp socket_errors platform_error buffered_tcp \
                async_tcp async_tcp_split async_udp async_timer async_file sync async_sync thread \
                process executor vector vector_drop_last vector_cleanup pool pool_full pool_nested map string split_public iter_map
        '
done
