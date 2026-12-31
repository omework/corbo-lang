# Corbo for IntelliJ IDEA and RustRover

Open a `.crb` or `.corbo` file in a trusted project. The plugin registers the
shared [TextMate grammar](../vscode/syntaxes/corbo.tmLanguage.json) and asks the
IDE to start `corboc lsp --stdio` for the project. Completion, diagnostics,
hover, definition, references, rename, code actions and semantic colors use the
compiler installed on your machine.

## Install from disk

1. Use IntelliJ Platform 2026.3 (build 263) or later with **TextMate Bundles**
   enabled. Automatic compiler services need the platform's
   [LSP module](https://plugins.jetbrains.com/docs/intellij/language-server-protocol.html).
   Builds without that module can still load the grammar.
2. Install [corboc](../../compiler/README.md#how-to-install).
   If you previously added a Corbo bundle or language server by hand, disable
   those duplicate registrations.
3. In **Settings → Plugins**, open the gear menu, choose **Install Plugin from
   Disk** and select `build/corbo-intellij-0.1.5.zip`. Keep the ZIP intact.
   Quit and reopen the IDE after upgrading.
   Verify that **Plugins → Installed → Corbo** shows 0.1.5.
4. Open a trusted project and a Corbo source file. The IDE manages one
   project-wide server. No user-defined LSP rules are needed.
5. Look for the black and white crow icon beside the filename. If it is plain text,
   right-click the file in the Project panel and use **Override File Type**
   to choose **Corbo**. In **Settings → Editor → File Types**, check that
   `*.crb` and `*.corbo` belong to Corbo.

```corbo
struct Item {
    value: i64;

    new() {
        self.value = 42;
    }
}

fn main() i64 {
    let item = Item::new();
    return item.value + 0;
}
```

Try Go to Declaration on `Item` in `Item::new()`. Change `item.value` to
`item.missing` to check diagnostics. Undo the change to restore type information.

## Compiler discovery

The [launcher](src/org/omework/corbo/Toolchain.java) uses `CORBOC` when set
to an absolute executable path. Otherwise it checks `$CARGO_HOME/bin`
(default `~/.cargo/bin`) followed by absolute directories on `PATH`. It never
automatically selects a compiler by searching project files. Use environment
variables visible to the IDE process and restart it after changing them.

The compiler discovers its installed `share/corbo/stdlib/src` directory.
Set `CORBO_STDLIB_DIR` to an absolute `stdlib/src` directory for another
checkout. The [provider](src/org/omework/corbo/CorboLspProvider.java) passes
this as a separate argument. The plugin downloads no executables.

## Colors

The Corbo file type requests its own highlighter. It uses the IDE's registered
grammar when available and loads the packaged copy directly if discovery is
still pending. Keywords, functions and type names have dedicated color keys.
Syntax colors work before the project resolves.
The dark palette follows RustRover’s Islands Dark colors. Corbo syntax
highlighting and server-resolved names use the same keys in IDEA and
RustRover. The lexer also colors built-ins when the server omits them.

| Corbo elements | Islands Dark and Darcula | Default light |
| --- | --- | --- |
| Structs, named types and identifiers | `#BCBEC4` | `#36383D` |
| `is` and `is not` | `#F5CE78` | `#895C00` |
| `guarantee` | `#80D7C6` on `#20473E` | `#80D7C6` on `#20473E` |
| Keywords, storage modifiers such as `!auto` and built-in types | `#CF8E6D` | `#95451D` |
| Result clauses and method properties, italic | `#F07178` | `#B33240` |
| Functions, methods and constructors | `#56A8F5` | `#155BA9` |
| Enum variants and constants, italic | `#C77DBB` | `#924581` |
| Numbers | `#2AACB8` | `#006F79` |
| Strings | `#6AAB73` | `#39702B` |
| Comments | `#7A7E85` | `#666C75` |

The editor paints a 4 px radius background behind the `guarantee` keyword
alone, using the existing TextMate tokens in the visible lines. The parentheses
and condition keep their own colors. The highlight adds no space to the line
and works even with the language server disabled.

Custom schemes may override these values.

## Folding

Click the folding marker next to the opening brace to collapse or expand a
multiline block. The IDE's Collapse and Expand actions work on nested blocks.
Blocks begin expanded. The builder skips strings, character literals and
comments using the same TextMate scopes as the editor. It needs no server.

## Build and test

Use Python 3, a JDK capable of reading the target SDK classes (JDK 26 tested)
and an installed IntelliJ-based IDE with the TextMate and LSP modules.
From `ide/intellij` on macOS, run

```sh
python3 build.py --ide "$HOME/Applications/RustRover.app" --test
```

Pass the path to your own IDE installation. The script compiles against the
local SDK, produces Java 21 bytecode, and packages the same grammar used by
VS Code. The ZIP contains the plugin JAR, grammar, language configuration and
licenses. The `--test` option requires `corboc` with std available. It exercises
the packaged classes, the SDK's bundle reader and a live LSP session.
On macOS, test editor creation and token read-back with the packaged ZIP.
The test starts a separate headless IDE with temporary settings. Optionally
append paths to existing Corbo files to highlight them in memory.

```sh
python3 test_editor.py "$HOME/Applications/IntelliJ IDEA.app" build/corbo-intellij-0.1.5.zip
```

See the [verification report](../../docs/cycles/INTELLIJ_0_1.md) for limits.
