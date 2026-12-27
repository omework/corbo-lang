# SPDX-License-Identifier: MIT OR Apache-2.0
"""Verify the migration ledger and load std through ordinary consuming packages."""
from argparse import ArgumentParser
from collections import Counter, defaultdict
from hashlib import sha256
from pathlib import Path, PurePosixPath
import re
import subprocess
import tempfile

STD = Path(__file__).resolve().parents[1] / "src"


def check_ledger(reference=None):
    ledger = (STD.parent / "MIGRATION.md").read_text()
    rows = re.findall(r"^\| `([^`]+\.crb)` \| (\w+)", ledger, re.MULTILINE)
    paths = {path for path, _ in rows}
    counts = Counter(status for _, status in rows)
    if len(paths) != len(rows) or counts != {"Complete": 7, "Native": 92, "Windows": 8}:
        raise ValueError(f"expected 107 distinct migration entries, found {len(paths)} with {counts}")
    if reference is not None:
        files = {path.relative_to(reference).as_posix() for path in reference.rglob("*.crb")}
        if files != paths:
            raise ValueError(f"migration path differences: {sorted(files ^ paths)}")
        digest = sha256()
        # The snapshot orders directory components before sibling filenames.
        for name in sorted(files, key=PurePosixPath):
            digest.update(name.encode() + b"\0")
            digest.update((reference / name).read_bytes() + b"\0")
        if f"`{digest.hexdigest()}`" not in ledger:
            raise ValueError("the reference sources differ from the recorded migration snapshot")
        print("PASS reference source paths and snapshot digest", flush=True)
    print(f"PASS migration ledger, {len(paths)} original files", flush=True)


def check(compiler, target):
    # A local import binds the terminal name. Keep names unique in each client,
    # including pairs such as net::tcp and net::asyn::tcp.
    groups = defaultdict(list)
    occurrences = defaultdict(int)
    files = 0
    for module in sorted({p.parent.relative_to(STD) for p in STD.rglob("*.crb")}):
        if module.parts[:2] == ("sys", "unix" if target.startswith("windows") else "win"):
            continue
        name = "::".join(("std", *module.parts))
        groups[occurrences[module.name]].append(name)
        occurrences[module.name] += 1
        files += len(list((STD / module).glob("*.crb")))
    with tempfile.TemporaryDirectory() as work:
        source = Path(work) / "inventory.crb"
        batches = [group[i:i+4] for group in groups.values() for i in range(0, len(group), 4)]
        for batch, names in enumerate(batches):
            print(target, *names, flush=True)
            imports = "".join(f"use {name};\n" for name in names)
            source.write_text(imports + "#(datastack:region_size=64K) fn main() i64 {return 42;}\n")
            output = source.with_name(f"inventory-{batch}.cpp")
            subprocess.run([compiler, "emit-cpp", source, "--stdlib-dir", STD, "--target", target,
                            "-o", output], check=True, timeout=600)
            if not output.stat().st_size:
                raise RuntimeError("empty module client")
    print(f"PASS {target} {sum(map(len,groups.values()))} modules, {files} files", flush=True)


if __name__ == "__main__":
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("compiler", type=Path)
    parser.add_argument("targets", nargs="*")
    parser.add_argument("--reference", type=Path, help="original stdlib/src directory")
    args = parser.parse_args()
    check_ledger(args.reference)
    for target in args.targets or ("macos-aarch64", "linux-x86_64", "windows-x86_64"):
        check(args.compiler.resolve(), target)
