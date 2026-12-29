# Matrice de vérification

| Périmètre | Rapport |
| --- | --- |
| [Attente des Futures et des tâches](cycles/FUTURE_WAITS.md) | Tests du compilateur, 23 clients natifs de la std, 37 exemples du README et 90 vérifications de génération C++ pour Linux et Windows. |
| [Corbo par l’exemple](cycles/README_EXAMPLES.md) | 31 exécutions natives et 6 diagnostics attendus sur macOS arm64. Les programmes sont identiques dans les deux langues. |
| [Portée des résultats et gardes asynchrones](stages/116-caller-scope.md#verification) | Réussite des 2 100 tests Rust, des 171 clients std par défaut sur macOS arm64 et des 90 émissions C++ pour Linux et Windows. |
| Dépôt unique, compilation et exécution | [Consolidation](cycles/CONSOLIDATION.md) |
| Bibliothèque avant la fusion | [Vérifications de la révision 62558b6](cycles/STDLIB_62558B6.md) |
| Coloration des contrats | [Tests des extensions](cycles/CONTRACT_COLORS.md) |

[Historique avant la consolidation](https://github.com/omework/corbo-lang/blob/pre-consolidation/docs/VERIFICATION_MATRIX-fr.md)
