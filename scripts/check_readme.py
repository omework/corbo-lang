#!/usr/bin/env python3
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Check both README tours and run each distinct Corbo program in isolation."""
import argparse
from pathlib import Path
import re
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
EXAMPLE = re.compile(
    r"^<!-- corbo ([\w-]+) (exit=\d+|error=E\d+)(?: stdout=(\S+))? -->\n"
    r"```rust\n(.*?)^```$", re.MULTILINE | re.DOTALL
)


def examples(filename):
    text = (ROOT / filename).read_text(encoding="utf-8")
    programs = EXAMPLE.findall(text)
    if not programs or len(programs) != text.count("```rust\n"):
        raise SystemExit(f"{filename}: give every Corbo example an expected outcome")
    if len({name for name, *_ in programs}) != len(programs):
        raise SystemExit(f"{filename}: duplicate example name")
    return programs


def verified_sources():
    programs = examples("README.md")
    if programs != examples("README-fr.md"):
        raise SystemExit("English and French examples or expectations differ")
    sources = {name: source for name, _, _, source in programs}
    for name, path in {
        "batch": "ownership/batch/src/main.crb",
        "vector": "collections/budget/main.crb",
        "slice": "basics/range/main.crb",
        "workers": "async/workers/main.crb",
    }.items():
        text = (ROOT / "examples" / path).read_text(encoding="utf-8")
        if sources.get(name, "").strip() != text.strip():
            raise SystemExit(f"README example {name} must match examples/{path}")
    return programs


def verify(compiler, name, outcome, stdout, source):
    with tempfile.TemporaryDirectory(prefix="corbo-readme-") as directory:
        root = Path(directory)
        (root / "main.crb").write_text(source, encoding="utf-8")
        binary = root / "demo"
        kind, expected = outcome.split("=")
        command = [compiler, "check" if kind == "error" else "build", "main.crb",
                   "--stdlib-dir", ROOT / "stdlib/src"]
        if kind == "exit":
            command.extend(["-o", binary])
        build = subprocess.run(command, cwd=root, capture_output=True, text=True, timeout=120)
        log = build.stdout + build.stderr
        if kind == "error":
            if build.returncode <= 0 or f"error[{expected}]" not in log:
                raise SystemExit(f"{name}: expected {expected}\n{log}")
        else:
            if build.returncode:
                raise SystemExit(f"{name}: build failed\n{log}")
            run = subprocess.run([binary], cwd=root, capture_output=True, text=True, timeout=15)
            if run.returncode != int(expected) or run.stdout != stdout.replace("\\n", "\n"):
                raise SystemExit(f"{name}: expected {outcome} stdout={stdout!r}, got {run}")
        print(f"{name}: {outcome}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--compiler", default="corboc")
    compiler = parser.parse_args().compiler
    if Path(compiler).is_file():
        compiler = Path(compiler).resolve()
    for program in verified_sources():
        verify(compiler, *program)


if __name__ == "__main__":
    main()
