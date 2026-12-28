# Contract colors in IntelliJ 0.1.5 and VS Code 0.3.1

Both plugins use the [shared TextMate grammar](../../ide/vscode/syntaxes/corbo.tmLanguage.json).
The scope `keyword.other.contract.corbo` covers `from`, `leaves`, `inherits`,
`drops` and `required` in signatures. Calls such as `Parser::from(value)`
keep their function color. The compiler and library APIs are unchanged.

## Executed on macOS

- In `ide/vscode`, `npm test` passed all 10 tests twice, with and without
  VS Code's C/C++ grammars. The token metadata showed italic `#F07178`
  in Corbo Night, including multiline declarations and either property order.
  The packaged VSIX contained the tested theme and grammar.
- In `ide/intellij`, `build.py --test` passed against the RustRover SDK,
  including the five contract tokens, contextual names and live compiler checks.
  The standalone SDK test queries the plugin's keys for the relevant words.
  Unrelated punctuation needs IDE services available during the editor test.
- `test_editor.py` opened the packaged ZIP in headless IntelliJ IDEA.
  Both file extensions passed color, italic and folding checks. Darcula and
  Islands Dark use `#F07178`. Default uses darker `#B33240` on light backgrounds.
  The current compiler checkout's `stdlib/src/collections.crb` also tokenized.

The isolated RustRover launch stopped at its license check. No interactive
editor session was tested. Third-party VS Code themes choose their own colors.
