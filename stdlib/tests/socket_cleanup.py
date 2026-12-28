# SPDX-License-Identifier: MIT OR Apache-2.0
"""Supplement normal loopback tests with an event trace at the POSIX boundary."""
from argparse import ArgumentParser
from pathlib import Path
import shutil
import subprocess
import tempfile

STD = Path(__file__).resolve().parents[1]


def trace_library(work):
    # Instrument the two successful descriptor acquisitions and the actual
    # close syscall in a disposable copy. No ownership or cleanup code changes.
    library = work / "stdlib"
    shutil.copytree(STD / "src", library)
    path = library / "sys/unix/native/socket/abi.crb"
    text = path.read_text()
    for name in ("open", "accept", "close"):
        start = text.index(f"pub fn {name}(")
        end = text.index("\n}", start)
        body = text[start:end].replace('includes={', 'includes={"stdio.h",', 1)
        if name == "close":
            marker = "::close(static_cast<int>(${socket}));"
            replacement = r'''{
                const int fd = static_cast<int>(${socket});
                const int rc = ::close(fd);
                fprintf(stderr, "close %d %d\n", fd, rc);
            }'''
        else:
            marker = "${handle} = fd;" if name == "open" else "${handle}=fd;"
            replacement = marker + r''' fprintf(stderr, "open %d 0\n", fd);'''
        if body.count(marker) != 1:
            raise RuntimeError(f"POSIX {name} boundary changed")
        text = text[:start] + body.replace(marker, replacement) + text[end:]
    path.write_text(text)
    return library


def verify(binary, expected):
    live = set()
    acquired = 0
    run = subprocess.run([binary], capture_output=True, timeout=60, text=True)
    if run.returncode != 42:
        raise RuntimeError(f"exit {run.returncode}: {run.stderr}")
    for event in run.stderr.splitlines():
        action, fd, status = event.split()
        if action == "open" and fd not in live:
            live.add(fd)
            acquired += 1
        elif action == "close" and fd in live and status == "0":
            live.remove(fd)
        else:
            raise RuntimeError(f"unexpected descriptor transition {event}, live {live}")
    if live or acquired != expected:
        raise RuntimeError(f"{live} still live after {acquired} acquisitions, expected {expected}")
    print(f"PASS {binary.name}: {acquired} descriptors, one close each", flush=True)


def main():
    parser = ArgumentParser()
    parser.add_argument("--compiler", type=Path, default=STD.parent.parent / "corboc-rs/target/release/corboc")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="corbo-close-") as directory:
        work = Path(directory)
        library = trace_library(work)
        for name, count in (("tcp", 3), ("tcp_split", 3), ("async_tcp_split", 3), ("udp", 2), ("socket_errors", 7)):
            output = work / name
            subprocess.run([args.compiler.resolve(), "build", STD / "tests" / f"{name}.crb",
                            "--stdlib-dir", library, "-o", output],
                           cwd=work, timeout=240, check=True)
            verify(output, count)


if __name__ == "__main__":
    main()
