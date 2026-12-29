# Verification matrix

| Scope | Evidence |
| --- | --- |
| [Future waits and launch handles](cycles/FUTURE_WAITS.md) | Compiler tests, 23 native std clients, 37 README examples and 90 cross-target C++ emission checks. |
| [Corbo by example](cycles/README_EXAMPLES.md) | 31 native executions and 6 expected diagnostics on macOS arm64. English and French programs match. |
| [Scoped results and async mutex guards](stages/116-caller-scope.md#verification) | 2,100 Rust tests, 171 default std clients on macOS arm64 and 90 C++ emission checks for Linux and Windows passed. |
| Single checkout, compiler, examples and std | [Consolidation](cycles/CONSOLIDATION.md) |
| Pre-merge std baseline | [Checks at 62558b6](cycles/STDLIB_62558B6.md) |
| Contract highlighting | [IntelliJ and VS Code tests](cycles/CONTRACT_COLORS.md) |
| Editor integration | [IntelliJ](cycles/INTELLIJ_0_1.md) · [VS Code](cycles/VSCODE_0_3.md) |

[Full pre-consolidation record](https://github.com/omework/corbo-lang/blob/pre-consolidation/docs/VERIFICATION_MATRIX.md)
