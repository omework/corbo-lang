# Documentation de Corbo

[English](README.md) · [Premier programme](../README-fr.md) · [Bibliothèque standard](../stdlib/README.md) · [Index des sources](STDLIB.md)

Le [guide unifié de Corbo](../specs/RULES.md) explique la propriété, les contrats
et la mémoire. Dans [le premier exemple](../examples/ownership/batch/src/main.crb),
le Future acquiert seulement `values`. L’appelant peut encore modifier `bias`.
Après `pending.await`, il retrouve le vecteur. Dans `main`, `join()` récupère le
résultat de la tâche lancée par Babi.

Pour le compilateur, consultez les [étapes de compilation](stages/README.md),
les [contrats de retour](../specs/RETURN_CONTRACTS.md) et le
[cycle de vie des méthodes](stages/129-method-lifecycle.md).
Le [rapport de vérification](cycles/CONSOLIDATION.md) indique les limites
observées avec cette version.

| Objectif | Guide |
| --- | --- |
| Choisir le compilateur et la bibliothèque | [Installation](COMPILER_REPOSITORY.md) |
| Comprendre les possessions, affectations et restitutions | [Guide unifié](../specs/RULES.md) |
| Utiliser un vecteur, un pool ou une table | [Collections](guides/COLLECTIONS_API.md) · [Tables](guides/HASH_MAP-fr.md) |
| Parcourir des éléments | [Itérateurs](guides/ITERATORS.md) |
| Découper une chaîne | [Texte UTF-8](guides/UTF8_STRINGS-fr.md) |
| Traiter un échec | [Résultats](guides/RESULTS-fr.md) |
| Lire ou écrire un fichier | [Fichiers et tampons](guides/FILE-fr.md) |
| Utiliser TCP, UDP ou HTTP | [Réseau](guides/NETWORKING.md) · [HTTP](guides/HTTP.md) |
| Lancer une tâche et communiquer | [Babi et threads](guides/ASYNC_API-fr.md) · [Canaux](guides/CHANNELS-fr.md) |
| Lire les arguments, encoder des octets ou mesurer une durée | [Arguments](guides/ARGUMENTS-fr.md) · [Données et temps](guides/BINARY_AND_TIME_API-fr.md) |
| Lire les compteurs mémoire | [Mesures](guides/RUNTIME_METRICS-fr.md) |
| Reproduire les vérifications | [Matrice](VERIFICATION_MATRIX-fr.md) · [État de la migration](IMPLEMENTATION_CHECKLIST-fr.md) |

Le [compilateur](../compiler/README.md) et le [runtime](../stdlib/native/runtime)
sont construits ensemble. Le [suivi de migration](../stdlib/MIGRATION.md)
relie les 107 anciens fichiers aux API actuelles. Le [tag pre-consolidation](https://github.com/omework/corbo-lang/tree/pre-consolidation)
conserve les anciens prototypes, la grammaire, les exemples et les rapports de validation.
