# Corbo

[English](README.md) · [Bibliothèque standard](stdlib/README.md) · [Référence](docs/STDLIB.md) · [Guides](docs/README-fr.md)

Corbo est un langage expérimental de programmation système. Le développeur
peut préciser quelle partie d'une valeur une opération utilise, qui en a la
possession et quand elle doit être restituée. C'est le principe du modèle
**Zero Ref**. Le code vérifié manipule des valeurs possédées et peut les
acquérir temporairement. La manipulation des adresses reste dans les blocs
`unchecked`.

Ce dépôt contient la [bibliothèque standard](stdlib/src), son
[runtime natif](stdlib/native/runtime) et des [exemples exécutables](stdlib/tests).
Le compilateur compatible est [corboc-rs](https://github.com/omework/corboc-rs/tree/45b3684801b8558a8dec37d77bf64a443848b780).
Les anciennes implémentations du compilateur et du runtime restent ici à titre historique.

## Acquérir un seul champ

Le type `Batch` contient un vecteur et un nombre à ajouter à son premier
élément. Pendant qu'un Future détient le vecteur, l'appelant peut encore
modifier le nombre.

```corbo
use std::Vector;

#(datastack:region_size=1K)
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
compiler=../corboc-rs/target/release/corboc-rs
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
