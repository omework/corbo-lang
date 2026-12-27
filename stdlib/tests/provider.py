# SPDX-License-Identifier: MIT OR Apache-2.0
"""Exercise both OpenSSL endpoints against an independent TLS peer on loopback."""
import os
from pathlib import Path
import socket
import ssl
import subprocess
import sys
import tempfile
import time

STD = Path(__file__).resolve().parents[1]
COMPILER = Path(sys.argv[1]).resolve() if len(sys.argv)>1 else STD.parent.parent / "corboc-rs/target/release/corboc-rs"


def build(work, role, port, name="localhost", root="root.pem"):
    fixture = (STD / f"tests/fixtures/tls/{role}.crb").read_text()
    source = work / f"{role}.crb"
    source.write_text(fixture.replace("12345", str(port)).replace("localhost", name).replace("root.pem", root))
    binary = work / role
    subprocess.run([COMPILER, "build", source, "--stdlib-dir", STD/"src", "-o", binary],
                   env=dict(os.environ, CXX=str(STD/"native/openssl-cxx")), check=True, timeout=180)
    return subprocess.Popen([binary], cwd=work)


def finish(proc, code):
    try:
        actual = proc.wait(timeout=10)
        if actual != code:
            raise RuntimeError(f"expected exit {code}, got {actual}")
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait()


def client(work, name, root, success):
    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    ctx.load_cert_chain(work/"root.pem", work/"key.pem")
    with socket.create_server(("127.0.0.1", 0)) as host:
        host.settimeout(10)
        proc = build(work, "client", host.getsockname()[1], name, root)
        try:
            with host.accept()[0] as raw:
                raw.settimeout(10)
                try:
                    with ctx.wrap_socket(raw, server_side=True) as peer:
                        if not success or peer.version() != "TLSv1.3" or peer.recv(1) != bytes([7]):
                            raise RuntimeError("unexpected client handshake or payload")
                        peer.sendall(bytes([42]))
                        peer.unwrap().close()
                except ssl.SSLError:
                    if success:
                        raise
        finally:
            finish(proc, 42 if success else 2)


def server(work):
    ctx = ssl.create_default_context(cafile=str(work/"root.pem"))
    with socket.create_server(("127.0.0.1",0)) as listener:
        endpoint = listener.getsockname()
    proc = build(work, "server", endpoint[1])
    try:
        for _ in range(100):
            try:
                raw = socket.create_connection(endpoint, timeout=10)
                break
            except ConnectionRefusedError:
                time.sleep(0.02)
        else:
            raise RuntimeError("server failed to listen")
        with raw, ctx.wrap_socket(raw, server_hostname="localhost") as peer:
            peer.sendall(bytes([7]))
            if peer.version() != "TLSv1.3" or peer.recv(1) != bytes([42]):
                raise RuntimeError("unexpected server handshake or payload")
            peer.unwrap().close()
    finally:
        finish(proc, 42)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        work = Path(directory)
        for cert in ["root", "other"]:
            subprocess.run(["openssl", "req", "-newkey", "rsa:2048", "-x509", "-nodes", "-days", "1",
                            "-subj", "/CN=localhost", "-addext", "subjectAltName=DNS:localhost",
                            "-keyout", cert + ".key", "-out", cert + ".pem"],
                           cwd=work, check=True, stderr=subprocess.PIPE)
        (work/"root.key").rename(work/"key.pem")
        client(work, "localhost", "root.pem", True)
        client(work, "wrong.invalid", "root.pem", False)
        client(work, "localhost", "other.pem", False)
        server(work)
        print("PASS TLS client, hostname rejection, trust rejection and server")
