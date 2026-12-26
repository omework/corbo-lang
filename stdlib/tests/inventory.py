# SPDX-License-Identifier: MIT OR Apache-2.0
"""Load every installed std directory through a normal consuming package."""
from collections import defaultdict
from pathlib import Path
import subprocess
import sys
import tempfile

STD = Path(__file__).resolve().parents[1] / "src"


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
    for target in sys.argv[2:] or ("macos-aarch64", "linux-x86_64", "windows-x86_64"):
        check(Path(sys.argv[1]).resolve(), target)
