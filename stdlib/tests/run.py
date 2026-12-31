# SPDX-License-Identifier: MIT OR Apache-2.0
"""Build standalone clients against the installed sources and run in fresh directories."""
from argparse import ArgumentParser
from pathlib import Path
import os
import shutil
import ssl
import subprocess
import sys
import tempfile

STD = Path(__file__).resolve().parents[1]
REPO = STD.parent
REPRO = REPO / "docs" / "reproducers"
CLIENTS = {p.stem: p for p in (STD / "tests").glob("*.crb")}
INTERNAL = {
    "split": "text",
    "zstd": "compression/zstd",
    "zstd_frame": "compression/zstd",
    "dictionary": "compression/zstd",
    "zentropy": "compression/zstd",
    "sequences": "compression/zstd",
    "fse": "compression/zstd",
    "reactor": "sys/net/reactor",
    "literals": "compression/zstd",
    "huffman": "compression/zstd",
    "extensions": "crypto/x509",
    "signature_der": "crypto/p256",
    "limbs": "crypto/p256",
    "nonce": "crypto/p256",
    "agreement": "crypto/p256",
    "key_errors": "crypto/p256",
    "scalar": "crypto/p256",
    "multiply_step": "crypto/p256",
    "point": "crypto/p256",
    "blake": "crypto/argon2id",
    "aes": "crypto/aes",
    "ghash": "crypto/aes",
    "http_errors": "net/http",
    "http_input": "net/http",
    "http_body": "net/http",
    "http": "net/http",
    "finished": "net/tls",
    "session_tcp": "net/tls",
    "flight": "net/tls",
    "hello": "net/tls",
    "identity": "crypto/x509",
    "path_rules": "crypto/x509",
    "x509": "crypto/x509",
    "file_path": "io",
    "dynamic_encode": "compression/gzip",
    "deflate": "compression/gzip",
    "entropy": "compression/gzip",
}
CLIENTS.update({k: STD / "tests/internal" / f"{k}.crb" for k in INTERNAL})
CLIENTS.update({
    "hex": REPRO / "std-hex/client.crb",
    "binary": REPRO / "std-binary/client.crb",
    "empty": REPRO / "std-binary/empty.crb",
})


# See STD-037. Keep the test entry's datastack policy and all the
# declarations it exercises in one source scope. No source rewriting.
SINGLE_SOURCE = {"net/tls", "crypto/p256", "crypto/x509"}


def test_source(work, key):
    if key in {"cert_policy", "cert_trust", "tls_trust"}:
        fixtures = STD / "tests/fixtures/x509"
        for path, name in [("leaf.pem", "a"), ("root.pem", "b")]:
            der = ssl.PEM_cert_to_DER_cert((fixtures / path).read_text())
            if key == "tls_trust" and name == "a":
                entry = len(der).to_bytes(3, "big") + der + bytes(2)
                body = bytes(1) + len(entry).to_bytes(3, "big") + entry
                der = bytes([11]) + len(body).to_bytes(3, "big") + body
            if name == "a":
                leaf_size = len(der)
            (work / name).write_bytes(der)
            (work / name).chmod(0o600)
        source = work / "checks.crb"
        source.write_bytes(CLIENTS[key].read_bytes() + b"\n" + (fixtures / "input.crb").read_bytes().replace(b"LEAF_SIZE", str(leaf_size).encode()))
        return source
    if key not in INTERNAL:
        return CLIENTS[key]
    module = INTERNAL[key]
    files = sorted((STD / "src" / module).glob("*.crb"))
    if module in SINGLE_SOURCE:
        source = work / "checks.crb"
        source.write_bytes(b"\n".join(f.read_bytes() for f in [CLIENTS[key], *files]))
        return source

    source = work / "checks"
    (source / "src").mkdir(parents=True)
    for path in files:
        shutil.copyfile(path, source / "src" / path.name)
    shutil.copyfile(CLIENTS[key], source / "src/main.crb")
    (source / "package.toml").write_text('[package]\nname = "checks"\n')
    return source


# Each scalar multiplication runs all 256 bit transitions. Keep
# these additional vectors selectable without changing the existing suite.
EXTENDED = {"agreement", "scalar", "sign", "ecdsa", "cert_trust", "tls_trust"}


NEGATIVE = {
    "sync": [("sync_guard_escape", "E0403")],
    "async_sync": [
        ("async_sync_guard_escape", "E0403"),
        ("async_sync_receiver_escape", "E0403"),
    ],
    "public_constructors": [("raw_guard", "E0204"), ("raw_half", "E0204")],
    "async_tcp_split": [
        ("async_tcp_split_overlap", "E0402"),
        ("async_tcp_split_retain", "E0404"),
    ],
    "tcp_split": [
        ("tcp_split_overlap", "E0402"),
        ("tcp_split_retain", "E0404"),
    ],
    "partial": [("partial_masked", "E0402")],
    "executor": [("executor_non_send", "E0309")],
    "babi": [
        ("babi_not_future", "expected a future"),
        ("babi_double_join", "E0401"),
        ("babi_blocking_join", "Future has no `join()`"),
        ("babi_masked", "E0404"),
        ("babi_non_send_block", "parameter requires send"),
        ("babi_non_send", "parameter requires send"),
        ("babi_non_send_output", "parameter requires send"),
        ("babi_result_masked", "E0402"),
    ],
    "thread_spawn": [
        ("thread_non_send", "parameter requires send"),
        ("thread_async", "E0308"),
    ],
    "iter_map": [("iter_map_output", "expected i64, found bool")],
    "string_split": [
        ("split_masked", "E0402"),
        ("split_second", "E0402"),
        ("split_write", "E0501"),
        ("split_advance", "E0402"),
    ],
    "map_loop": [("map_repeated_key", "repeated sequence insertion requires a finite contents summary")],
    "map_key": [
        ("map_missing_hash", "missing method"),
        ("map_wrong_contract", "incompatible parameter contract for"),
    ],
    "string_range": [
        ("string_range_escape", "E0408"),
        ("string_range_masked", "E0402"),
        ("string_range_overlap", "E0402"),
        ("string_range_read", "E0501"),
        ("string_range_retain", "E0404"),
    ],
    "string": [("string_write", "E0501")],
    "vector_drop_last": [
        ("drop_last_read", "E0501"),
        ("drop_last_view", "E0410"),
        ("drop_last_alias", "E0402"),
        ("vector_item_move", "E0404"),
    ],
    "pool": [("pool_conflict", "E0406")],
    "session_tcp": [("session_private", '"new" is private to its defining module')],
    "buffered_reader": [
        ("buffered_masked", "E0402"),
        ("buffered_send", "parameter requires send"),
        ("buffered_escape", "E0403"),
    ],
    "http_limits": [
        ("http_readonly", "E0501"),
        ("http_header_write", "E0501"),
        ("http_escape", "returns or contains input storage from [req.line]"),
    ],
}


def run(compiler, key, run_timeout=None, cpu=None):
    with tempfile.TemporaryDirectory(prefix="corbo-std-") as directory:
        work = Path(directory)
        binary = work / "test-client"
        source = test_source(work, key)
        library = STD / "src"
        for case, diagnostic in NEGATIVE.get(key, ()):
            invalid = STD / "tests/negative" / f"{case}.crb"
            result = subprocess.run(
                [compiler, "check", invalid, "--stdlib-dir", library],
                cwd=work, capture_output=True, text=True, timeout=60,
            )
            if result.returncode == 0 or diagnostic not in result.stderr:
                raise RuntimeError(f"{invalid.name}: expected {diagnostic}, got {result.stderr}")
        large_build = key in EXTENDED or key in {
            "private_pem", "private_der", "cert_pem", "p256_pem", "key_errors",
            "cert_key", "cert_point", "cert_issuer", "cert_chain", "tls_path",
            "gzip_stream", "zstd_stream", "flight", "session_tcp", "tls_tcp",
            "cert_policy", "protected_io",
        }
        build_limit = 480 if large_build else 240
        subprocess.run(
            [compiler, "build", source, "--stdlib-dir", library, "-o", binary,
             *(["--cpu", cpu] if cpu else [])],
            cwd=work, check=True, timeout=build_limit,
        )
        # Building the compiler in debug mode and running generated native
        # code are distinct costs. Give long-running vectors a separate limit.
        large = {
            "rsa_public_pem", "rsa_private_pem", "p256_pem", "decode_zstd",
            "encode_zstd", "cert_pem", "nonce", "finished", "zentropy",
            "dynamic_encode", "pkcs8", "pkcs8_pem", "multiply_step",
            "flight", "session_tcp", "tls_tcp", "protected_io", "cert_issuer",
            "cert_policy", "http_fixed", "http_chunk", "http_outcomes",
            "public_file", "public_file_errors",
        }
        timeout = 5 if key == "babi_exit" else (300 if key in large else 90)
        if key in {"argon2id", "zstd_stream"}:
            # Zstandard round-trips with both complete workspaces. Initializing
            # 131072 bytes and 36864 words dominates the native run.
            timeout = 1200
        if key in EXTENDED:
            timeout = 14400
        arguments = [binary, "A"] if key == "process" else [binary]
        result = subprocess.run(arguments, cwd=work, timeout=run_timeout or timeout,
                                stdout=subprocess.PIPE if key in {"weak_handler", "vector_cleanup", "pool", "map_key", "babi_cleanup", "babi_required", "babi_exit"} else None)
        if key == "babi_exit" and result.stdout != b"done done ":
            raise RuntimeError(f"main exited before both workers completed {result.stdout!r}")
        if key == "babi_required" and result.stdout != b"41 42 after 9 done":
            raise RuntimeError(f"wrong implicit completion order {result.stdout!r}")
        if key == "babi_cleanup" and result.stdout != b"1 2 1 7 ":
            raise RuntimeError(f"wrong completion cleanup order {result.stdout!r}")
        # Duplicate argument, lookup temporaries, then stored keys in reverse order.
        if key == "map_key" and result.stdout != b"11 3 2 1 2 1 ":
            raise RuntimeError(f"wrong key cleanup order {result.stdout!r}")
        if key == "pool" and result.stdout != b"31 10 42 77 ":
            raise RuntimeError(f"wrong pool cleanup order {result.stdout!r}")
        if key == "weak_handler" and result.stdout != bytes([42, 43]):
            raise RuntimeError(f"wrong independent cleanup trace {result.stdout!r}")
        if key == "vector_cleanup" and result.stdout != b"3 3 2 1 4 ":
            raise RuntimeError(f"wrong item cleanup order {result.stdout!r}")
        if result.returncode != 42:
            raise RuntimeError(f"expected exit 42, got {result.returncode}")
        if key == "string_range":
            for case in range(1, 6):
                failure = subprocess.run(
                    arguments, cwd=work, timeout=run_timeout or timeout, capture_output=True,
                    env={**os.environ, "CORBO_INVALID_RANGE": str(case)},
                )
                if failure.returncode == 0 or b"invalid String range or UTF-8 boundary" not in failure.stderr:
                    raise RuntimeError(f"range case {case} failed to trap: {failure}")
        if key == "file_default" and (work / "file-default").exists():
            raise RuntimeError("default mode test left a file behind")
        if key in {"files", "async_file", "buffered_file", "public_file", "public_file_errors"} and ((work / "a").exists() or (work / "b").exists()):
            raise RuntimeError("file cleanup failed")


def main():
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("--compiler", type=Path, default=REPO / "target/release/corboc")
    parser.add_argument("--cpu", help="pass a target CPU to each native build")
    parser.add_argument("--extended", action="store_true",
                        help="include full P-256 point, signing and verification vectors")
    parser.add_argument("--run-timeout", type=int, help="override each native execution limit in seconds")
    parser.add_argument("cases", nargs="*", help="named clients, including extended cases")
    args = parser.parse_args()
    if args.run_timeout is not None and args.run_timeout <= 0:
        parser.error("--run-timeout must be positive")
    defaults = set(CLIENTS)
    if not args.extended:
        defaults -= EXTENDED
    if not args.cases and not args.extended:
        print("Additional vectors available with --extended:", ", ".join(sorted(EXTENDED)), flush=True)
    cases = args.cases or sorted(defaults)
    unknown = set(cases) - CLIENTS.keys()
    if unknown:
        parser.error("unknown clients " + ", ".join(sorted(unknown)))
    failed = []
    for key in cases:
        try:
            run(args.compiler.resolve(), key, args.run_timeout, args.cpu)
            print(f"PASS {key}", flush=True)
        except (OSError, RuntimeError, subprocess.SubprocessError) as error:
            print(f"FAIL {key} {error}", file=sys.stderr, flush=True)
            failed.append(key)
    print(f"{len(cases)-len(failed)} passed, {len(failed)} failed")
    return int(bool(failed))


if __name__ == "__main__":
    sys.exit(main())
