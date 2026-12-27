# SPDX-License-Identifier: MIT OR Apache-2.0
"""Build and run Windows clients on a native host or with MinGW and Wine."""
import argparse
from pathlib import Path
import subprocess
import tempfile

STD = Path(__file__).resolve().parents[1]
CLIENTS = ("fixtures/windows/iocp", "async_tcp", "async_udp", "async_timer",
           "tcp", "tcp_split", "partial", "udp", "sync", "clock", "random", "file_default")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("compiler", type=Path)
    parser.add_argument("--target", default="windows-x86_64",
                        choices=["windows-x86_64", "windows-aarch64"])
    parser.add_argument("--cxx", help="cross C++ compiler or linker wrapper")
    parser.add_argument("--wine", help="Wine executable for the compatibility checks")
    args = parser.parse_args()
    # Explicit protected file ACLs require a native Windows filesystem.
    cases = CLIENTS if args.wine else (*CLIENTS, "public_file", "async_file")
    for key in cases:
        with tempfile.TemporaryDirectory(prefix="corbo-win-") as work:
            exe = Path(work) / "client.exe"
            command = [args.compiler.resolve(), "build", STD / "tests" / f"{key}.crb",
                       "--stdlib-dir", STD / "src", "--target", args.target, "-o", exe]
            if args.cxx:
                command.extend(["--cxx", args.cxx])
            subprocess.run(command, cwd=work, check=True, timeout=600)
            result = subprocess.run([args.wine, exe] if args.wine else [exe],
                                    cwd=work, timeout=120)
            if result.returncode != 42:
                raise RuntimeError(f"{key} returned {result.returncode}")
            print(f"PASS {args.target} {key}", flush=True)


if __name__ == "__main__":
    main()
