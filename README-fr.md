# Corbo

[English](README.md) · [Bibliothèque standard](stdlib/README.md) · [Référence](docs/STDLIB.md) · [Spécifications](specs/) · [Guides](docs/README-fr.md)

Corbo est un langage expérimental de programmation système. Le développeur
peut préciser quelle partie d'une valeur une opération utilise, qui en a la
possession et quand elle doit être restituée. C'est le principe du modèle
**Zero Ref**. Le code vérifié manipule des valeurs possédées et peut les
acquérir temporairement. La manipulation des adresses reste dans les blocs
`unchecked`.

Ce dépôt contient la [bibliothèque standard](stdlib/src), son
[runtime natif](stdlib/native/runtime) et des [exemples exécutables](stdlib/tests).
Le compilateur compatible est [corboc-rs](https://github.com/omework/corboc-rs/tree/62558b660c63aaef123fec9e203a3e006c618ebd).
Les anciennes implémentations du compilateur et du runtime restent ici à titre historique.

[Exécuter le premier exemple](#compiler-et-exécuter) · [Limiter un vecteur](#limiter-un-vecteur) · [Découper du texte](#découper-du-texte) · [Lancer deux tâches](#lancer-deux-tâches)

Les quatre programmes sont écrits en Corbo. GitHub utilise la coloration
Rust pour les afficher. Dans VS Code, [Corbo Night](ide/vscode/README.md)
utilise la grammaire Corbo.

## Acquérir un seul champ

Le type `Batch` contient un vecteur et un nombre à ajouter à son premier
élément. Pendant qu'un Future détient le vecteur, l'appelant peut encore
modifier le nombre.

```rust
use std::Vector;

#(datastack: region_size = 1K)
struct Batch {
    values: Vector<i64>;
    bias: i64;

    new() {
        self.values = Vector<i64>::new();
        self.bias = 0;
    }
}

async fn fill(batch: Batch{values}) {
    yield;
    batch.values.push(40);
}

fn main() i64 {
    let batch = Batch::new();
    let pending = fill(batch);

    batch.bias = 2;
    pending.join();

    return batch.values[0] + batch.bias;
}
```

`Batch{values}` sélectionne uniquement le vecteur. Dès la création de
`pending`, ce champ devient indisponible. L'affectation de `bias` reste
valide car elle touche un champ distinct. L'appel à `join()` mène le
Future à son terme et restitue `values`. Le programme retourne **42**.

Essayez de lire le vecteur avant `pending.join()`. Le compilateur refuse
l'accès. Ce [test négatif](stdlib/tests/negative/partial_masked.crb) vérifie
la même règle avec une seconde écriture.

## Compiler et exécuter

Installez une version stable récente de Rust avec Cargo et une chaîne de
compilation C++17. Placez `corboc-rs` à côté de `corbo-lang`. Le
[guide d'installation](docs/COMPILER_REPOSITORY.md) précise la révision
testée et explique comment utiliser un autre emplacement. Depuis la racine
de ce dépôt, compilez le [paquet d'exemple](examples/current/src/main.crb).

```sh
cargo build --manifest-path ../corboc-rs/Cargo.toml --release --locked
compiler=../corboc-rs/target/release/corboc
mkdir -p build
"$compiler" check examples/current --stdlib-dir stdlib/src
"$compiler" build examples/current --stdlib-dir stdlib/src -o build/batch
./build/batch
echo $?
```

Le programme fixe son code de sortie sans écrire dans le terminal. La
dernière commande affiche `42`. L'option `--stdlib-dir` sélectionne les
sources de ce dépôt. On peut aussi vérifier un seul fichier ou surveiller
un paquet pendant son édition.

```sh
"$compiler" check stdlib/tests/vector.crb --stdlib-dir stdlib/src
"$compiler" check examples/current --stdlib-dir stdlib/src --watch
```

## Limiter un vecteur

Le [programme complet](examples/readme/budget/main.crb) réserve une région
de 1 Kio pour les éléments. Le vecteur commence vide. Chaque appel à
`push` ajoute un entier dans cette région.

```rust
use std::Vector;

#(datastack: region_size = 1K)
fn main() i64 {
    let numbers = Vector<i64>::new();
    let next: i64 = 10;

    while next <= 14 {
        numbers.push(next);
        next += 2;
    }

    return numbers[0] + numbers[1] + numbers[2];
}
```

Les valeurs sont `10`, `12` et `14`. Le programme retourne leur somme, **36**.

## Découper du texte

Dans [cet exemple](examples/readme/range/main.crb), `é` occupe deux octets
en UTF-8. L'intervalle commence à l'octet 3 et s'arrête avant l'octet 5.

```rust
use std::String;

#(datastack: region_size = 1K)
fn main() i64 {
    let text = String::new();
    text.push_str("café");

    {
        let accent := text[3..5];
        if accent.len() != 2 {
            return 1;
        }
    }

    text.push_str("!");
    if text.len() != 6 {
        return 2;
    }

    return 0;
}
```

`accent` utilise les octets de `text` sans les copier. À la fin du bloc,
`text` retrouve la totalité de ses octets. On peut alors ajouter `!`.
Le programme retourne **0** si les deux longueurs sont correctes.

## Lancer deux tâches

[Ce programme](examples/readme/workers/main.crb) confie deux tâches à
Babi avant d'attendre leurs résultats. Chaque tâche cède la main une fois
puis retourne `21`.

```rust
use std::babi;

async fn answer() i64 {
    yield;
    return 21;
}

fn main() i64 {
    let left = babi::spawn(answer());
    let right = babi::spawn(answer());

    return left.join() + right.join();
}
```

Chaque `join()` récupère un résultat. Le programme retourne **42**.

Pour lancer un autre exemple, remplacez `range` par `budget` ou `workers`.

```sh
"$compiler" build examples/readme/range/main.crb --stdlib-dir stdlib/src -o build/example
./build/example
echo $?
```

## Lire les spécifications

Le dossier [specs](specs/) contient les 22 fichiers Markdown de la racine
de [corboc-rs à la révision 62558b6](https://github.com/omework/corboc-rs/tree/62558b660c63aaef123fec9e203a3e006c618ebd).
Commencez par les [règles révisées](specs/RULES_REVISION.md), les
[acquisitions partielles](specs/PARTIAL_RESOURCES.md) et
[la mémoire](specs/MEMORY_ALLOCATION.md). Les copies sont identiques aux
originaux. Consultez les [étapes du compilateur](docs/stages/README.md) et les
[contrats de retour](specs/RETURN_CONTRACTS.md). Les liens des copies exactes
conservent les chemins du dépôt du compilateur. Ouvrez les originaux pour les suivre.

## Explorer la bibliothèque

| Question | Guide | Exemple |
| --- | --- | --- |
| Où grandit un vecteur ? | [Collections](docs/COLLECTIONS_API.md) | [Destruction des éléments](stdlib/tests/vector_cleanup.crb) |
| Comment extraire une partie d'une chaîne ? | [Bornes UTF-8](docs/UTF8_STRINGS-fr.md) | [Intervalles imbriqués](stdlib/tests/string_range.crb) |
| Comment réutiliser un flux après la lecture tamponnée ? | [Fichiers](docs/FILE-fr.md) | [Tampon](stdlib/tests/buffered_file.crb) |
| Comment préparer une lecture et une écriture en parallèle ? | [Réseau](docs/NETWORKING.md) | [Connexion TCP](stdlib/tests/tcp_split.crb) |
| Quand choisir Babi ou un thread dédié ? | [Exécution asynchrone](docs/ASYNC_API-fr.md) | [Babi](stdlib/tests/babi.crb) |
| Comment propager un échec ? | [Résultats](docs/RESULTS-fr.md) | [Minuterie](stdlib/tests/async_timer.crb) |

## Contribuer à la bibliothèque

```sh
python3 stdlib/tests/run.py --compiler "$compiler" vector partial string_range babi
python3 scripts/stdlib_docs.py --check
```

La [matrice de vérification](docs/VERIFICATION_MATRIX.md) distingue les niveaux de
test par plateforme. Le [suivi de la migration](stdlib/MIGRATION.md) recense
les changements d'API. L'[index des guides](docs/README-fr.md) sépare la
documentation actuelle des travaux antérieurs conservés dans le dépôt.

## Licences

[MIT](LICENSE-MIT) ou [Apache-2.0](LICENSE-APACHE). La bibliothèque conserve
les [mentions des tiers](stdlib/THIRD_PARTY_NOTICES.txt).
