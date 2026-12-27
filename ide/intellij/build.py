"""Build the installable ZIP against a local IntelliJ Platform 263+ SDK."""
import argparse
import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
from xml.etree import ElementTree
from zipfile import ZIP_DEFLATED, ZipFile

ROOT = Path(__file__).resolve().parent
RESOURCES = ROOT / "resources"
VSCODE = ROOT.parent / "vscode"


def compile_java(source, dest, classpath):
    subprocess.run(["javac", "-proc:none", "--release", "21", "-encoding", "UTF-8",
                    "-cp", classpath, "-d", str(dest),
                    *sorted(map(str, source.rglob("*.java")))], check=True)


def package(classes):
    manifest = ElementTree.parse(RESOURCES / "META-INF/plugin.xml")
    version = manifest.findtext("version")
    output = ROOT / "build" / f"corbo-intellij-{version}.zip"
    output.parent.mkdir(exist_ok=True)
    jar = io.BytesIO()
    with ZipFile(jar, "w", ZIP_DEFLATED) as z:
        icon = (RESOURCES / "META-INF/pluginIcon.svg").read_text()
        z.writestr("icons/corbo.svg", icon.replace('width="40" height="40"', 'width="16" height="16"'))
        z.write(VSCODE / "syntaxes/corbo.tmLanguage.json", "corbo.tmLanguage.json")
        for directory in [classes, RESOURCES]:
            for path in sorted(directory.rglob("*")):
                if path.is_file():
                    z.write(path, path.relative_to(directory).as_posix())

    # Use the same grammar, language ID and extensions in both editors.
    source = json.loads((VSCODE / "package.json").read_text())
    bundle = {key: source[key] for key in ["name", "version", "publisher", "engines"]}
    bundle["contributes"] = {key: source["contributes"][key] for key in ["languages", "grammars"]}
    with ZipFile(output, "w", ZIP_DEFLATED) as z:
        z.writestr("corbo/lib/corbo.jar", jar.getvalue())
        z.writestr("corbo/textmate/package.json", json.dumps(bundle, indent=2))
        for item in bundle["contributes"]["grammars"]:
            path = Path(item["path"])
            z.write(VSCODE / path, "corbo/textmate/" + path.as_posix())
        z.write(VSCODE / "language-configuration.json", "corbo/textmate/language-configuration.json")
        for license in ["LICENSE", "LICENSE-APACHE"]:
            z.write(VSCODE / license, "corbo/" + license)
    print(output, flush=True)
    return output


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ide", type=Path, required=True, help="Local IDEA or RustRover installation")
    parser.add_argument("--test", action="store_true", help="Run SDK, archive and live corboc checks")
    args = parser.parse_args()
    ide = args.ide.expanduser().resolve()
    if (ide / "Contents").is_dir():
        ide /= "Contents"
    textmate = ide / "plugins/textmate-plugin/lib"
    jars = [ide / "lib", ide / "lib/modules", textmate, textmate / "modules"]
    if not textmate.is_dir() or not (ide / "lib").is_dir():
        parser.error("Choose an IntelliJ installation with the TextMate Bundles plugin.")
    cp = os.pathsep.join(str(directory / "*") for directory in jars if directory.exists())
    with tempfile.TemporaryDirectory() as work:
        classes = Path(work) / "classes"
        compile_java(ROOT / "src", classes, cp)
        output = package(classes)
        if args.test:
            from verify import verify
            verify(output, Path(work), cp, compile_java)


if __name__ == "__main__":
    main()
