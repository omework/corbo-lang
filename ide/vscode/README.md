# Corbo for Visual Studio Code

Open a `.crb` or `.corbo` file to use Corbo highlighting, line comments, bracket matching
and automatic pairing of quotes. The extension works with your selected theme,
including Fleet Dark. To try the bundled palette, run **Preferences: Color
Theme** and select **Corbo Night**. Installation leaves your settings alone.

Corbo Night uses italic coral red (`#F07178`) for `from`, `leaves`,
`inherits`, `drops` and `required` in signatures. Other themes can style
the TextMate scope `keyword.other.contract.corbo`.

## Compiler services

Install a build of `corboc` that supports `corboc lsp`. Open a trusted workspace
and a Corbo file. The extension starts the server over stdio. It tries
`$CARGO_HOME/bin/corboc` (default `~/.cargo/bin/corboc`), then `corboc` on PATH.
Set `corbo.server.path` to override the executable and `corbo.server.stdlib` to
point at an alternate `stdlib/src` directory. Reload the window after changes.

- Hover over a resolved identifier to inspect its type or signature.
- Use Go to Definition, Find All References and Rename Symbol for project names.
- Request completions with Ctrl+Space or type `.` after a known receiver.
- Open Problems for diagnostics from unsaved files. Related locations can point
  to earlier ownership transfers and declarations in other files.
- Open Quick Fix on a reported edit to preview the proposed change. For example,
  a missing semicolon is suggested only when the corrected source parses.

The server checks through constant evaluation. Use `corboc build` to see backend
and toolchain errors. Navigation requires successful resolution. A failed parse
may still offer completions from a previous matching prefix. Inspect rename edits
before applying them, particularly around native blocks and generic code.
Disable `corbo.server.enabled` for syntax highlighting alone. Untrusted workspaces
keep highlighting and themes with no compiler process.

## What the colors mean

Corbo Night uses a charcoal editor with mint keywords, italic coral contracts, pale blue
types, gold functions, lilac fields and constants, pink strings and green
annotations. Struct declarations and uses keep the same pale blue in
Corbo Night whether the server is running or the grammar is working alone.
In `alias new = !auto new;`, the whole `!auto` marker uses the storage modifier color (mint in Corbo Night).
The extension colors `is` and `is not` gold (`#F5CE78` in dark themes and
`#895C00` in light themes). Only the word `guarantee` gets mint text
(`#80D7C6`) on a dark green background (`#20473E`) with a 4 px radius and
no extra padding. Both decorations use the shared TextMate grammar and work
with the language server disabled.

Try the [batch example](../../examples/ownership/batch/src/main.crb)
or [Vector](../../stdlib/src/collections.crb).

```corbo
pub fn index(self, i: read usize) T
    leaves self - .data[i] {
    guarantee(i < self.data.len());
    return self.data[i];
}
```

- Declarations include `new`, `extend`, `storage<T>`, `system fn` and `alias`.
- Contracts include `retain read send`, `scope`, `!send`, partial parameters
  and result clauses such as `from`, `leaves` and `inherits`.
- Expressions include `:=`, ranges, `.await`, `?`, layout constants,
  `narrow`, `addrof` and `valueof`.
- Inside `unchecked`, the editor uses VS Code's C and C++ grammars for
  `@c` and `@c++`. The built-in Corbo grammar recognizes assembly labels,
  instructions, registers and `${name}` operands in `@asm`.

The TextMate grammar supplies lexical highlighting. The server adds semantic tokens for resolved names.
For example, the editor uses spelling and context to distinguish a constant
from a type. Use **Developer: Inspect Editor Tokens and Scopes** to inspect
the scopes of a token.

## Run or install

From the repository root, open a development window.

```sh
npm ci --prefix ide/vscode
code --extensionDevelopmentPath="$PWD/ide/vscode" examples/ownership/batch/src/main.crb
```

To install a persistent copy, use Node.js 22 or newer and the VS Code CLI.

```sh
mkdir -p build
cd ide/vscode
npm ci
npm test
npx --yes --package @vscode/vsce vsce package --out ../../build/corbo.vsix
code --install-extension ../../build/corbo.vsix --force
```

Alternatively use **Extensions → … → Install from VSIX…**. After an update,
run **Developer: Reload Window** and check for **Corbo** in the status bar.

## Verify the connection

After `npm ci`, run `node test/live.cjs /absolute/path/to/corboc`. The test
opens an unsaved file, waits for a constant evaluation error, corrects the
document, checks that the diagnostic disappears, then shuts down the server.

## Check the grammar

`npm test` runs the TextMate tokenizer against focused examples and checks
that each installed std source and client finishes in the root scope. To
test embedded language tokenization as well, set `VSCODE_CPP_EXTENSION` to
the directory containing VS Code's bundled C/C++ extension manifest.

```sh
VSCODE_CPP_EXTENSION="/Applications/Visual Studio Code.app/Contents/Resources/app/extensions/cpp" npm test
```

The VSIX includes the language client. Install the compiler separately. Available under [MIT](LICENSE) or [Apache 2.0](LICENSE-APACHE).
