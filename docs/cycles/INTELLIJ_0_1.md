# Corbo IntelliJ plugin 0.1.4

Editor integration only. The compiler, grammar rules of the language, std
interfaces and ownership semantics were unchanged.

## 0.1.4 on macOS arm64

- IDEA and RustRover used identical 0.1.3 JARs and Islands Dark scheme
  resources, yet the reported colors differed. 0.1.4 assigns explicit
  Corbo keys using the RustRover palette, including resolved methods,
  fields and enum variants. The original black and white crow has no
  outer stroke. Both SVG sizes were rendered with the IDE SVG loader.
- The archive, SDK and live corboc tests passed against both installed
  SDKs. The headless IDEA editor checked ten token examples in Darcula
  and Islands Dark, including italic enum variants. It checked the light
  type colors, nested folding, both file extensions and four project files.
  The headless test loads the bundled Islands Dark resource directly when
  the test profile does not register UI themes.
- RustRover's separate headless profile reported no valid license before
  starting its editor checks. The SDK test passed, but interactive comparison
  of the two products after upgrade is still pending.
- All nine VS Code integration tests passed.

## 0.1.3 on IntelliJ IDEA 2026.3.2, macOS arm64

- Built and tested the ZIP with `build.py --test`. All 15 primitive
  spellings use `CORBO_BUILTIN`. The live server supplied four struct tokens
  and left the sample primitive colors to the lexer. The LSP customizer
  maps Corbo's `type` tokens to the built-in key when supplied.
- The initial folding test found that IntelliJ represented Corbo files as
  plain text for language services. Corbo now uses the flat TextMate file
  model with a Corbo root so IDEA selects the Corbo folding builder.
- `test_editor.py` verified both type colors in Darcula and Default for both
  extensions. The IDE folding service returned three nested, expanded ranges
  with `{…}` placeholders. The sample included quoted braces, a character,
  a comment, a one-line block and an incomplete function. All four existing
  project files also passed the editor token read-back check.
- Rendered the packaged monochrome crow SVGs with the platform SVG loader
  at 16 and 40 pixels.

## 0.1.2 on IntelliJ IDEA 2026.3.2, macOS arm64

0.1.1 passed direct lexer checks but opening a file closed the tab. IDEA's
default editor stored dynamic TextMate tokens as global type indices. During
editor creation, `getTextAttributes()` retrieved index -1 and threw an
`ArrayIndexOutOfBoundsException`. Reproduced with `EditorHighlighterFactory`
in a separate headless IDEA process.

0.1.2 registers the bundled TextMate editor highlighter provider for Corbo.
This keeps the existing grammar and colors and stores dynamic scopes in the
TextMate storage implementation. The provider belongs to the required SDK
plugin and is not copied into the Corbo JAR.

- The archive, SDK and live server checks passed.
- `test_editor.py` loaded the final ZIP in an isolated IDEA profile. It
  checked every token's attributes, the complete document extent and both
  Item colors in the sample for each supported extension. It also read
  database.crb, main.crb, dispatcher.crb and error.crb in memory successfully.
  This exercises the failing editor operation without opening a GUI window.

## 0.1.1 on IntelliJ IDEA 2026.3.2, macOS arm64

The installed 0.1.0 started corboc, but a user reported uncolored source.
That version relied on bundle detection and only provided a plugin icon.
0.1.1 registers both extensions and the file icon directly.

- `python3 ide/intellij/build.py --ide "$HOME/Applications/IntelliJ IDEA.app" --test`
  passed the archive, offline grammar lexer and key checks, including an
  unnamed scope, plus the live server tests.
- A temporary headless IDEA application with separate settings loaded the
  ZIP contents. FileTypeManager selected Corbo for both extensions. The IDE
  resolved the SVG resource and selected CorboHighlighterFactory. An initial
  run exposed an unnamed TextMate scope. After handling it, the full sample
  tokenized with Darcula foregrounds `#80D7C6` for struct, `#A7C9FA` for Item
  at declaration and use, and `#F1BE8D` for new.

## 0.1.0 on macOS arm64

- `python3 ide/intellij/build.py --ide "$HOME/Applications/RustRover.app" --test`
  built the ZIP with JDK 26 against the RustRover RR-263.9005.96 platform.
  The check loaded the packaged provider classes and XML references,
  verified the light and dark color resources and tested file filtering,
  Cargo and PATH lookup, paths with spaces and invalid overrides.
- The JetBrains bundle detector identified the extracted grammar as a
  VS Code format TextMate bundle. The SDK reader loaded `source.corbo` with
  both file extensions. The initial test incorrectly used the legacy
  `info.plist` reader. The test now checks the format and uses the SDK's
  VS Code reader.
- The command from the launcher started the installed `corboc` from
  `cbc7e01`. A valid program importing `std::Vector` had no diagnostics.
  An invalid edit produced a diagnostic. The declaration, typed parameter,
  generic argument and constructor path all received the struct token.
  A definition request on the constructor path found the struct declaration.
- `cd ide/vscode && node --test test/*.test.cjs` passed all nine checks,
  including the shared grammar, Corbo Night struct colors, std source
  tokenization and server options.

## Limits

Interactive rendering, upgrades in an open editor and restart behavior still
need visual confirmation. Windows and Linux were not exercised. No plugin
was published.
