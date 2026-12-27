# Corbo for VS Code 0.2.0

Editor support for the corboc-rs edition. The language and the compiler are
unchanged. See [installation and reproduction](../../ide/vscode/README.md).

The earlier grammar colored obsolete Rust-style keywords and could treat
a method called `send` as a qualifier. It selected a single native language.
The current grammar distinguishes method calls from contracts, handles
parentheses inside annotations, and preserves Corbo operands inside C/C++
expressions. Corbo Night is optional.

On macOS arm64 with Node 22, all six tests passed both with the bundled VS Code
C/C++ grammars loaded and in isolated mode. The corpus test tokenized 356
library sources and clients. Each file ended in the root grammar context.
Focused tests checked selected scopes, color separation and recovery after
embedded blocks. The VSIX contains the grammar and theme without the test
dependencies.

The corpus check detects state leaking across lines. It cannot certify every
token, identify every declaration semantically or predict user theme overrides.
