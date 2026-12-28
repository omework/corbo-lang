# SPDX-License-Identifier: MIT OR Apache-2.0
"""Exercise the platform clients through the last supported cross-target stage."""
from pathlib import Path
import subprocess
import sys
import tempfile

STD = Path(__file__).resolve().parents[1]
COMPILER = Path(sys.argv[1]).resolve() if len(sys.argv)>1 else STD.parent.parent / "corboc-rs/target/release/corboc"


PLATFORM_CLIENTS = (
    "files", "public_file", "public_file_errors", "random", "clock", "sockets",
    "async_tcp", "async_tcp_split", "async_udp", "async_file", "async_timer", "sync", "async_sync",
    "tcp", "tcp_split", "partial", "udp", "socket_errors", "platform_error", "buffered_tcp", "gcm", "sha256",
)


def main():
    with tempfile.TemporaryDirectory(prefix="corbo-targets-") as directory:
        for arch in ("aarch64", "x86_64"):
            for os in ("windows", "linux"):
                extra = ("fixtures/windows/iocp",) if os == "windows" else ()
                for name in PLATFORM_CLIENTS + extra:
                    target = f"{os}-{arch}"
                    output = Path(directory) / f"{target}-{Path(name).stem}.cpp"
                    command = [
                        COMPILER, "emit-cpp", STD / "tests" / f"{name}.crb",
                        "--stdlib-dir", STD / "src", "--target", target, "-o", output,
                    ]
                    subprocess.run(command, cwd=directory, check=True, timeout=240)
                    code = output.read_text()
                    if not code:
                        raise RuntimeError(f"empty C++ for {name} on {target}")
                    if os == "windows" and "defined(_WIN64)" not in code:
                        raise RuntimeError(f"missing Windows ABI check for {name}")
                    if name in extra and "CancelIoEx(" not in code:
                        raise RuntimeError("missing IOCP cancellation")
                    print(f"PASS {target} emit-cpp {name}", flush=True)


if __name__ == "__main__":
    main()
