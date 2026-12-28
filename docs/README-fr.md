# Documentation de Corbo

[English](README.md) · [Premier programme](../README-fr.md) · [Bibliothèque standard](../stdlib/README.md) · [Index des sources](STDLIB.md)

Dans [le premier exemple](../examples/current/src/main.crb), le Future prend
possession du champ `values`. L'appelant garde accès à `bias`. Après `join()`,
il retrouve les deux champs. Cette séparation permet de décrire ce qu'une
fonction utilise sans introduire de références dans le code vérifié.

Pour le compilateur, consultez les [étapes de compilation](stages/README.md),
les [contrats de retour](../specs/RETURN_CONTRACTS.md) et le
[cycle de vie des méthodes](stages/129-method-lifecycle.md).
Le [rapport de vérification](cycles/STDLIB_62558B6.md) indique les limites
observées avec cette version.

| Objectif | Guide |
| --- | --- |
| Choisir le compilateur et la bibliothèque | [Installation](COMPILER_REPOSITORY.md) |
| Comprendre les possessions, affectations et restitutions | [Modèle actuel](CURRENT_MODEL.md) |
| Utiliser un vecteur, un pool ou une table | [Collections](COLLECTIONS_API.md) · [Tables](HASH_MAP-fr.md) |
| Parcourir des éléments | [Itérateurs](ITERATORS.md) |
| Découper une chaîne | [Texte UTF-8](UTF8_STRINGS-fr.md) |
| Traiter un échec | [Résultats](RESULTS-fr.md) |
| Lire ou écrire un fichier | [Fichiers et tampons](FILE-fr.md) |
| Utiliser TCP, UDP ou HTTP | [Réseau](NETWORKING.md) · [HTTP](HTTP.md) |
| Lancer une tâche et communiquer | [Babi et threads](ASYNC_API-fr.md) · [Canaux](CHANNELS-fr.md) |
| Lire les arguments, encoder des octets ou mesurer une durée | [Arguments](ARGUMENTS-fr.md) · [Données et temps](BINARY_AND_TIME_API-fr.md) |
| Lire les compteurs mémoire | [Mesures](RUNTIME_METRICS-fr.md) |
| Reproduire les vérifications | [Matrice](VERIFICATION_MATRIX-fr.md) · [État de la migration](IMPLEMENTATION_CHECKLIST-fr.md) |

Cette édition utilise `corboc-rs` et le runtime de `stdlib/native/`. Le
[suivi de la migration](../stdlib/MIGRATION.md) conserve la correspondance
avec les 107 anciens fichiers. Les répertoires `runtime/`, `rust_frontend/`,
`prototype/` et `examples/features/`, la grammaire à la racine et les anciennes
notes sur les références concernent les versions antérieures. Leurs mesures
et audits restent propres aux versions étudiées.
