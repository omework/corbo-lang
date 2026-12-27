# VS Code 0.3.0 verification

Tested on macOS with Node.js 22.16 and the companion corboc-rs working tree.
The historical compiler pins in earlier reports are unchanged.

Run from `ide/vscode`.

```sh
npm ci
npm test
node test/live.cjs /absolute/path/to/corboc
npx --yes --package @vscode/vsce vsce package --out /tmp/corbo.vsix
```

All eight extension tests passed. They cover syntax and the theme, tokenizer
state across installed sources, extension capabilities and argument handling.
The VSIX includes the client entry point and its production dependencies.
The compiler is installed separately.

The live check uses the client's JSON-RPC library and the same stdio arguments
as the extension. An unsaved document with a zero divisor produced E0704.
Replacing the buffer with a valid program cleared the report at version 2.
The server completed the shutdown and exit handshake.

The companion compiler's `tests/lsp.rs` covers unsaved companion files,
UTF-16 changes, stale versions, project navigation and rename, completions,
semantic tokens, quick fixes and ownership labels. These checks do not
exercise an interactive VS Code window or prove behavior on other platforms.
