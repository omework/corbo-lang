"""Exercise an existing Corbo ZIP with a separate headless macOS IDE profile."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import tempfile
from zipfile import ZipFile

from build import ROOT


def run(ide, archive, samples, work):
    launch = json.loads((ide / "Resources/product-info.json").read_text())["launch"][0]
    (work / "config").mkdir()
    plugins = work / "plugins"
    with ZipFile(archive) as package:
        package.extractall(plugins)
    lib = plugins / "editor-test/lib"
    lib.mkdir(parents=True)
    classes = work / "classes"
    source = ROOT / "test/org/omework/corbo/EditorTest.java"
    subprocess.run(["javac", "-proc:none", "--release", "21", "-cp", str(ide / "lib/*"),
                    "-d", str(classes), str(source)], check=True)
    with ZipFile(lib / "editor-test.jar", "w") as jar:
        entry = "org/omework/corbo/EditorTest.class"
        jar.write(classes / entry, entry)
        jar.writestr("META-INF/plugin.xml", """<idea-plugin>
          <id>org.omework.corbo.test</id><name>Corbo test</name><version>1</version>
          <depends>com.intellij.modules.platform</depends>
          <extensions defaultExtensionNs="com.intellij">
            <appStarter id="corbocheck" implementation="org.omework.corbo.EditorTest" internal="true"/>
          </extensions>
        </idea-plugin>""")
    options = [s.replace("$APP_PACKAGE", str(ide.parent)).replace("$APP_HOME", str(ide))
               for s in launch["additionalJvmArguments"]]
    paths = [f"-Didea.{p}.path={work / p}" for p in ("config", "plugins", "system", "log")]
    cp = os.pathsep.join(str(ide / "lib" / jar) for jar in launch["bootClassPathJarNames"])
    result = subprocess.run([str(ide / "jbr/Contents/Home/bin/java"), "-Xmx1600m", *options,
                             "-Djava.awt.headless=true", f"-Didea.home.path={ide}", *paths,
                             "-cp", cp, "com.intellij.idea.Main", "corbocheck", *samples],
                            timeout=90, text=True, stdout=subprocess.PIPE)
    print(result.stdout)
    result.check_returncode()
    if "Corbo editor checks passed." not in result.stdout:
        raise RuntimeError("The test starter did not complete")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("ide", type=Path)
    parser.add_argument("archive", type=Path)
    parser.add_argument("samples", type=Path, nargs="*")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as work:
        run(args.ide.resolve() / "Contents", args.archive,
            [str(p.resolve()) for p in args.samples], Path(work))
