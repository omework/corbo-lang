# Corbo for Visual Studio Code

Open a `.crb` file to use Corbo highlighting, line comments, bracket matching
and automatic pairing of quotes. The extension works with your selected theme,
including Fleet Dark. To try the bundled palette, run **Preferences: Color
Theme** and select **Corbo Night**. Installation leaves your settings alone.

## What the colors mean

Corbo Night uses a charcoal editor with mint keywords and contracts, pale blue
types, gold functions, lilac fields and constants, pink strings and green
annotations. Try the [batch example](../../examples/current/src/main.crb)
or [Vector](../../stdlib/src/collections.crb).

```corbo
pub fn index(self, i: read usize) T
#(return: partial self.data in scope(i: unique)) {
    return self.data[i];
}
```

- Declarations include `new`, `extend`, `storage<T>`, `system fn` and `alias`.
- Contracts include `retain read send`, `scope`, `!send`, partial parameters
  and nested `#(type: …)` and `#(return: …)` annotations.
- Expressions include `:=`, ranges, `.await`, `?`, layout constants,
  `narrow`, `addrof` and `valueof`.
- Inside `unchecked`, the editor uses VS Code's C and C++ grammars for
  `@c` and `@c++`. The built-in Corbo grammar recognizes assembly labels,
  instructions, registers and `${name}` operands in `@asm`.

Highlighting is lexical. The compiler resolves names and checks contracts.
For example, the editor uses spelling and context to distinguish a constant
from a type. Use **Developer: Inspect Editor Tokens and Scopes** to inspect
the scopes of a token.

## Run or install

From the repository root, open a development window.

```sh
code --extensionDevelopmentPath="$PWD/ide/vscode" examples/current/src/main.crb
```

To install a persistent copy, use Node.js 22 or newer and the VS Code CLI.

```sh
mkdir -p build
cd ide/vscode
npm ci
npm test
npx --yes --package @vscode/vsce vsce package --out ../../build/corbo.vsix
code --install-extension ../../build/corbo.vsix
```

Alternatively use **Extensions → … → Install from VSIX…**. After an update,
run **Developer: Reload Window** and check for **Corbo** in the status bar.

## Check the grammar

`npm test` runs the TextMate tokenizer against focused examples and checks
that each installed std source and client finishes in the root scope. To
test embedded language tokenization as well, set `VSCODE_CPP_EXTENSION` to
the directory containing VS Code's bundled C/C++ extension manifest.

```sh
VSCODE_CPP_EXTENSION="/Applications/Visual Studio Code.app/Contents/Resources/app/extensions/cpp" npm test
```

The packaged extension is declarative. The test libraries are development
dependencies only. Available under [MIT](LICENSE) or [Apache 2.0](LICENSE-APACHE).
