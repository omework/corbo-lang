"""Exercise the shipped classes against the SDK, then the actual resolved language server."""
import os
import zipfile
from xml.etree import ElementTree
from pathlib import Path
import tempfile, subprocess, json

def frame(method, params, ident=None):
    message = dict(jsonrpc="2.0", method=method, params=params)
    if ident is not None:
        message["id"] = ident
    raw = json.dumps(message).encode()
    return b"Content-Length: %d\r\n\r\n" % len(raw) + raw

def check(command):
    text = """use std::Vector;
struct Item { value: i64; pub new() { self.value = 42; } }
fn get(item: read Item) i64 { return item.value + 0; }
fn main() i64 {
    let v = Vector<Item>::new();
    let x = Item::new();
    return get(x);
}"""
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp).resolve() / "main.crb"
        path.write_text(text)
        doc = {"uri": path.as_uri()}
        data = b"".join([
            frame("initialize", {"capabilities": {}, "rootUri": path.parent.as_uri()}, 1),
            frame("initialized", {}),
            frame("textDocument/didOpen", {"textDocument": dict(doc, text=text, languageId="corbo", version=1)}),
            frame("textDocument/semanticTokens/full", {"textDocument": doc}, 2),
            frame("textDocument/definition", {"textDocument": doc, "position": {"line": 5, "character": 13}}, 3),
            frame("textDocument/didChange", {"textDocument": dict(doc, version=2), "contentChanges": [{"text": "fn main(){missing();}"}]}),
            frame("textDocument/semanticTokens/full", {"textDocument": doc}, 5),
            frame("shutdown", None, 4), frame("exit", None),
        ])
        buf = subprocess.run(command, input=data, cwd=tmp, stdout=subprocess.PIPE,
                             check=True, timeout=40).stdout
        messages = {}
        diagnostics = {}
        while buf:
            headers, buf = buf.split(b"\r\n\r\n", 1)
            n = int(headers.split(b":")[1])
            msg = json.loads(buf[:n])
            buf = buf[n:]
            if "id" in msg:
                messages[msg["id"]] = msg["result"]
            elif msg["method"] == "textDocument/publishDiagnostics":
                diagnostics[msg["params"]["version"]] = msg["params"]["diagnostics"]
        assert diagnostics[1] == [] and diagnostics[2], diagnostics
        assert messages[3]["range"]["start"] == {"line":1, "character":7}, messages[3]
        legend = messages[1]["capabilities"]["semanticTokensProvider"]["legend"]["tokenTypes"]
        tokens = messages[2]["data"]
        line = column = 0
        items = []
        for i in range(0, len(tokens), 5):
            dy, dx, size, kind, flags = tokens[i:i+5]
            line += dy
            column = dx if dy else column + dx
            spelling = text.splitlines()[line][column:column+size]
            if spelling == "i64":
                # A missing semantic token leaves the lexical primitive color intact.
                assert legend[kind] == "type"
            if spelling == "Item":
                items.append((line, legend[kind], flags))
        assert items == [(1, "struct", 1), (2, "struct", 0), (4, "struct", 0), (5, "struct", 0)], items
        print("Live corboc: diagnostics, definition and four struct tokens passed.")


def verify(output, work, cp, compile_java):
    with zipfile.ZipFile(output) as package:
        package.extractall(work)
        jar = work / "corbo/lib/corbo.jar"
        manifest = json.loads(package.read("corbo/textmate/package.json"))
        assert set(manifest["contributes"]["languages"][0]["extensions"]) == {".crb", ".corbo"}
        assert "main" not in manifest
        grammar = json.loads(package.read("corbo/textmate/syntaxes/corbo.tmLanguage.json"))
        assert grammar["scopeName"] == "source.corbo"
    with zipfile.ZipFile(jar) as plugin:
        assert json.loads(plugin.read("corbo.tmLanguage.json")) == grammar
        icon = ElementTree.fromstring(plugin.read("icons/corbo.svg"))
        assert icon.get("width") == icon.get("height") == "16"
        extensions = ElementTree.fromstring(plugin.read("META-INF/plugin.xml")).find("extensions")
        file_type = extensions.find("fileType")
        assert set(file_type.get("extensions").split(";")) == {"crb", "corbo"}
        assert file_type.get("language") == extensions.find("lang.syntaxHighlighterFactory").get("language") == "Corbo"
        provider = extensions.find("editorHighlighterProvider")
        assert provider.get("filetype") == file_type.get("name")
        assert provider.get("implementationClass") == (
            "org.jetbrains.plugins.textmate.language.syntax.highlighting.TextMateEditorHighlighterProvider")
        for name in ["META-INF/plugin.xml", "META-INF/corbo-lsp.xml"]:
            root = ElementTree.fromstring(plugin.read(name))
            for extension in root.find("extensions"):
                for attr in ("implementation", "implementationClass"):
                    if attr in extension.attrib and extension.tag != "editorHighlighterProvider":
                        assert extension.get(attr).replace(".", "/") + ".class" in plugin.namelist()
                if "file" in extension.attrib:
                    colors = {key.get("name"): key.find("value/option").get("value")
                              for key in ElementTree.fromstring(plugin.read(extension.get("file")))}
                    assert colors["CORBO_STRUCT"] != colors["CORBO_BUILTIN"]
    cp = str(jar) + os.pathsep + cp
    tests = work / "tests"
    compile_java(Path(__file__).parent / "test", tests, cp)
    home = work / "user with spaces"
    binary = "corboc.exe" if os.name == "nt" else "corboc"
    compiler = home / ".cargo/bin" / binary
    compiler.parent.mkdir(parents=True)
    compiler.touch(mode=0o755)
    cmd = subprocess.check_output(["java", "-ea", "-cp", str(tests) + os.pathsep + cp,
                                   "org.omework.corbo.PluginTest", str(home), binary, str(work / "corbo/textmate")], text=True)
    print("Archive, SDK providers, colors and tool discovery passed.")
    check(cmd.splitlines()[-3:])
