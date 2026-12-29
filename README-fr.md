# Corbo

[English](README.md) · [Bibliothèque standard](stdlib/README.md) · [Référence](docs/STDLIB.md) · [Gestion de la mémoire](specs/MEMORY_ALLOCATION.md) · [Spécifications](specs) · [Guides](docs/README-fr.md)

Corbo est un langage expérimental de programmation système. Une fonction peut prendre possession d’une valeur, la modifier et la rendre automatiquement.

[**Comment fonctionne Corbo**](specs/RULES.md) réunit les sept règles de propriété, la lecture des signatures et la gestion de la mémoire dans un seul guide en anglais. Commencez par ce guide ou essayez directement l’exemple ci-dessous.

## Une valeur, deux noms, un seul propriétaire actif

`result` vaudra-t-il 40 ou 42 ? `:=` confie temporairement la valeur de `count` à `current`. Les deux noms se relaient pour accéder à la même valeur.

<!-- corbo first exit=0 -->
```rust
fn main() {
    let count = 40;

    {
        let current := count;
        current += 2;
    }

    let result = count;
}
```

**42.** À la fermeture du bloc, `current` rend la valeur à `count`. Corbo appelle cela la **restitution**. La modification reste visible après le bloc.

### Et si on enlevait les accolades ?

**Refusé · E0402** — À la dernière ligne, `current` possède encore la valeur de `count`. Rétablissez le bloc intérieur pour terminer l’acquisition avant de lire `count`.

<!-- corbo mask error=E0402 -->
```rust
fn main() {
    let count = 40;
    let current := count;
    current += 2;
    let result = count;
}
```

C’est le modèle **Zero Ref** de Corbo. Le code vérifié manipule des valeurs. Le compilateur suit qui peut utiliser chaque valeur et quand une acquisition prend fin. La manipulation directe des adresses reste dans `unchecked`.

## Corbo par l’exemple

[Installer](#installation) · [Exécuter un exemple](#compiler-et-exécuter) · [Spécifications](#lire-les-spécifications)

- [Les bases du langage](#les-bases-du-langage) — Boucles, tuples, constructeurs et filtrage par motif
- [Absence et erreurs](#absence-et-erreurs) — `Option`, `Result` et retours anticipés
- [Possession et appels](#possession-et-appels) — Copie des scalaires, `read`, `retain`, `from` et `scope`
- [Tableaux et acquisitions partielles](#tableaux-et-acquisitions-partielles) — Taille fixe, indexation et `leaves`
- [Code générique](#code-générique) — Listes de types et contrats de méthodes
- [Mémoire et collections](#mémoire-et-collections) — Disposition, régions, vecteurs, pools, tables de hachage, UTF-8 et itérateurs
- [Asynchronisme et threads](#asynchronisme-et-threads) — Sélection de champs, Babi, minuteurs, verrous et canaux
- [Fichiers et code natif](#fichiers-et-code-natif) — Fermeture de fichiers, `unchecked` et C++

Chaque programme est autonome. Les exemples marqués **Refusé** illustrent une règle que vous pouvez vérifier avec `corboc check`. GitHub affiche le code Corbo avec la coloration Rust.

## Installation

Ce dépôt réunit [corboc](compiler/README.md), son serveur de langage, la
[bibliothèque standard](stdlib/src), le [runtime natif](stdlib/native/runtime),
les [extensions](ide/README.md) et les [spécifications](specs/README.md).

Installez Rust stable, Cargo et une chaîne de compilation C++17. Sur macOS,
installez les outils en ligne de commande de Xcode. Le [guide du compilateur](compiler/README.md#how-to-install)
précise les dépendances Linux, la configuration de la bibliothèque et CMake.

```sh
git clone https://github.com/omework/corbo-lang.git
cd corbo-lang
cargo install --locked --path .
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
export CORBO_STDLIB_DIR="$PWD/stdlib/src"
corboc --version
```

Pour la coloration Corbo et le serveur de langage, installez [le plugin IntelliJ IDEA et RustRover](ide/intellij/README.md) ou [l’extension VS Code](ide/vscode/README.md).

## Compiler et exécuter

Enregistrez le premier programme dans `main.crb`. Utilisez le même terminal que pour l’installation. Le premier exemple utilise `fn main() {}`. Il se termine sans rien afficher, avec le code de sortie `0` que révèle la dernière commande. La valeur `42` reste dans la variable locale `result`.

Certains exemples utilisent `fn main() i64` pour rendre le résultat d’un calcul visible avec `echo $?`. Si vous retournez une valeur, indiquez son type explicitement. Pour un outil en ligne de commande, la convention est de retourner `0` en cas de succès et un code non nul en cas d’échec.

```sh
corboc check main.crb
corboc build main.crb -o demo
./demo
echo $?
```

<details>
<summary>Compiler le paquet Batch depuis ce dépôt</summary>

Pour compiler le [paquet d’exemple](examples/ownership/batch/src/main.crb) avec les
sources locales, exécutez ces commandes à la racine du dépôt.

```sh
cargo build --release --locked
compiler=target/release/corboc
mkdir -p build
"$compiler" check examples/ownership/batch --stdlib-dir stdlib/src
"$compiler" build examples/ownership/batch --stdlib-dir stdlib/src -o build/batch
./build/batch
echo $?
```

Le programme fixe son code de sortie sans écrire dans le terminal. La
dernière commande affiche `42`. L'option `--stdlib-dir` sélectionne les
sources de ce dépôt. On peut aussi vérifier un seul fichier ou surveiller
un paquet pendant son édition.

```sh
"$compiler" check stdlib/tests/vector.crb --stdlib-dir stdlib/src
"$compiler" check examples/ownership/batch --stdlib-dir stdlib/src --watch
```

</details>

## Les bases du langage

### Retourner deux valeurs

`read` autorise la lecture de l’entrée. Le type de retour décrit une paire. La décomposition donne un nom à chaque composante.

<!-- corbo tuple exit=0 -->
```rust
fn split_minutes(total: read i64) (i64, i64) {
    return (total / 60, total % 60);
}

fn main() {
    let (hours, minutes) = split_minutes(125);
    let total = hours * 60 + minutes;
}
```

`125` minutes donnent `(2, 5)`. L’appelant retrouve **125** minutes.

### Sauter une itération ou terminer la boucle

`0..10` exclut 10. `continue` saute les nombres pairs et `break` arrête la boucle à 7. La somme vaut **9**.

<!-- corbo flow exit=0 -->
```rust
fn main() {
    let sum = 0;

    for n in 0..10 {
        if n == 7 {
            break;
        }
        if n % 2 == 0 {
            continue;
        }
        sum += n;
    }
}
```

### Construire un point en lecture seule

Chaque constructeur initialise tous les champs. Les arguments déterminent la surcharge à appeler. Après la construction, `: read` protège le point entier. La différence des sommes vaut **42**.

<!-- corbo new exit=42 -->
```rust
struct Point: read {
    x: i64;
    y: i64;

    new() {
        self.x = 0;
        self.y = 0;
    }

    new(x: read i64, y: read i64) {
        self.x = x;
        self.y = y;
    }

    fn sum(self: read) i64 {
        return self.x + self.y;
    }
}

fn main() i64 {
    let origin = Point::new();
    let point = Point::new(12, 30);
    return point.sum() - origin.sum();
}
```

### Oublier un champ

**Refusé · E0414** — Même pour un `Point` modifiable, chaque sortie réussie du constructeur exige les deux coordonnées. Le diagnostic désigne `y`. Ajoutez `self.y = 0;` pour terminer l’initialisation.

<!-- corbo missing error=E0414 -->
```rust
struct Point {
    x: i64;
    y: i64;

    new() {
        self.x = 0;
    }
}

fn main() {
    let point = Point::new();
}
```

### Distinguer une commande et sa donnée

Seule la variante `Add` contient un montant. `match` le rend disponible dans la branche correspondante. Les deux commandes ramènent `total` à zéro, puis à **42**.

<!-- corbo enum exit=42 -->
```rust
enum Command {
    Add(i64),
    Reset,
}

fn apply(total: i64, command: retain Command) {
    match command {
        Command::Add(amount) => { total += amount; },
        Command::Reset => { total = 0; }
    }
}

fn main() i64 {
    let total = 99;
    apply(total, Command::Reset);
    apply(total, Command::Add(42));
    return total;
}
```

### Tester une variante avant d’acquérir son contenu

`is not` vérifie la variante. Le `return` conditionnel quitte immédiatement `adjust` pour `Reset`. Pour `Add`, la garde après `;` peut lire `amount`. Seul le corps du bloc peut le modifier. À la fin du bloc, la commande récupère le montant mis à jour.

<!-- corbo guarded-enum exit=42 -->
```rust
enum Command {
    Add(i64),
    Reset,
}

fn adjust(command: Command) {
    return if command is not Command::Add;

    if command is Command::Add(amount); amount > 0 {
        amount += 2;
    }
}

fn main() i64 {
    let command = Command::Add(40);
    adjust(command);

    if command is Command::Add(amount) {
        let result = amount;
        return result;
    }
    return 0;
}
```
## Absence et erreurs

### Extraire une valeur facultative

Importez `Option` pour nommer le type. `Some` et `None` sont directement disponibles. `if let` entre dans le bloc seulement si une valeur existe. Remplacez `84` par `83` pour obtenir **1** au lieu de **42**.

<!-- corbo option exit=42 -->
```rust
use std::Option;

fn half(n: read i64) Option<i64> {
    if n % 2 == 0 {
        return Some(n / 2);
    }
    return None;
}

fn main() i64 {
    if let value = half(84) {
        return value;
    }
    return 1;
}
```

### Propager une erreur et choisir où la traiter

`?` propage l’erreur déclarée à travers `score`. Dans `main`, `?.return(1)` transforme l’échec en code de sortie **1**. `score(2)` donne **42**. Essayez `score(0)` pour suivre le chemin d’erreur.

<!-- corbo result exit=42 -->
```rust
use std::Result;

enum InputError {
    Empty,
}

fn average(sum: read i64, count: read i64) Result<i64, InputError> {
    if count == 0 {
        return Err(InputError::Empty);
    }
    return Ok(sum / count);
}

fn score(count: read i64) Result<i64, InputError> {
    let mean = average(80, count)?;
    return Ok(mean + 2);
}

fn main() i64 {
    let points = score(2)?.return(1);
    return points;
}
```

## Possession et appels

### Copier un scalaire puis le passer à une fonction

`let copy = original` copie l’entier. Chaque appel ordinaire acquiert temporairement `copy` et le restitue après l’incrément. L’addition finale donne `20 + 22`.

<!-- corbo copy exit=0 -->
```rust
fn increment(n: i64) {
    n += 1;
}

fn main() {
    let original = 20;
    let copy = original;

    increment(copy);
    increment(copy);
    let sum = original + copy;
}
```

### Promettre un accès en lecture seule

**Refusé · E0501** — Avec `read` sur le paramètre, l’écriture dans `increment` devient illégale. Retirez `read` si la fonction doit modifier la valeur de l’appelant.

<!-- corbo readonly error=E0501 -->
```rust
fn increment(n: read i64) {
    n += 1;
}

fn main() {
    let count = 40;
    increment(count);
}
```

### Céder un billet définitivement

`let pass = ticket` transfère tout le billet. `redeem` le reçoit définitivement avec `retain`. Le numéro de place est un scalaire, donc `number` en contient une copie indépendante. Le programme retourne **42**.

<!-- corbo move exit=42 -->
```rust
struct Ticket {
    seat: i64;

    new(seat: read i64) {
        self.seat = seat;
    }
}

fn redeem(ticket: retain Ticket) i64 {
    let number = ticket.seat;
    return number;
}

fn main() i64 {
    let ticket = Ticket::new(42);
    let pass = ticket;
    return redeem(pass);
}
```

### Utiliser deux fois le même billet

**Refusé · E0401** — `retain` signifie **aucune restitution**. Une fois le premier appel terminé, le billet reste indisponible.

<!-- corbo moved error=E0401 -->
```rust
struct Ticket {
    new() {}
}

fn redeem(ticket: retain Ticket) {}

fn main() {
    let ticket = Ticket::new();
    redeem(ticket);
    redeem(ticket);
}
```

### Indiquer les origines possibles du résultat

`from a | b` autorise les deux origines. Tant que `winner` vit, l’appelant ne peut accéder à aucun des deux candidats. Ici, la fonction choisit `right`, qui passe à `22`. Après restitution, la somme vaut **42**.

<!-- corbo from exit=42 -->
```rust
fn larger(a: i64, b: i64) i64
from a | b {
    if a > b {
        return a;
    }
    return b;
}

fn main() i64 {
    let left = 20;
    let right = 21;

    {
        let winner := larger(left, right);
        winner += 1;
    }

    return left + right;
}
```

### Limiter une acquisition à une portée

`scope` limite la durée de vie du handle retourné. `from value` désigne l’entrée qu’il garde acquise. `*handle` donne accès à la valeur. À la fin du bloc, `count` est de nouveau disponible et vaut **42**.

<!-- corbo handle exit=42 -->
```rust
use std::Handle;

fn wrap(value: i64) scope Handle<i64>
from value {
    return Handle::new(value);
}

fn main() i64 {
    let count = 40;

    {
        let handle = wrap(count);
        let value := *handle;
        value += 2;
    }

    return count;
}
```

## Tableaux et acquisitions partielles

### Construire chaque élément séparément

`[Counter; 3]` a une longueur fixe. La répétition appelle `Counter::new()` trois fois. Modifier le premier compteur laisse les deux autres à zéro. La somme vaut **42**.

<!-- corbo array exit=42 -->
```rust
struct Counter {
    n: i64;

    new() {
        self.n = 0;
    }
}

fn main() i64 {
    let counters: [Counter; 3] = [Counter::new(); 3];
    counters[0].n = 42;
    return counters[0].n + counters[1].n + counters[2].n;
}
```

### Acquérir deux éléments distincts

`pair[i]` appelle `index`. La clause `leaves` désigne la partie qui peut devenir indisponible. Le compilateur prouve que les indices `0` et `1` sont distincts. Les deux acquisitions peuvent donc coexister. La somme vaut **42**.

<!-- corbo leaves exit=42 -->
```rust
struct Pair {
    values: [i64; 2];

    new() {
        self.values = [20, 22];
    }

    fn index(self, i: read usize) i64
    leaves self - .values[i] {
        return self.values[i];
    }
}

fn main() i64 {
    let pair = Pair::new();
    let left := pair[0];
    let right := pair[1];
    return left + right;
}
```

### Acquérir deux fois le même élément

**Refusé · E0406** — Les deux acquisitions visent l’élément zéro. Passez le second indice à `1` ou terminez la première acquisition avant la seconde.

<!-- corbo conflict error=E0406 -->
```rust
fn main() i64 {
    let values: [i64; 2] = [20, 22];
    let first := values[0];
    let again := values[0];
    return first + again;
}
```

## Code générique

### Limiter un paramètre de type avec `is`

`is` énumère les types acceptés. Ici, l’appelant choisit explicitement `i64` et obtient **42**.

<!-- corbo generic exit=0 -->
```rust
#(type: T is i32 | i64)
fn twice(value: read T) T {
    return value + value;
}

fn main() {
    let answer = twice<i64>(21);
}
```

### Décrire une méthode requise

`with` précise les méthodes que le type doit fournir. Ici, `same` exige une méthode `eq` dont les opérandes sont en lecture seule. La [bibliothèque standard](stdlib/src/primitives/scalars.crb) la fournit pour les entiers. Ainsi, `same(21, 21)` donne `true`.

<!-- corbo constraint exit=0 -->
```rust
#(type: T with {
    fn eq(self: read, other: read Self) bool;
})
fn same(a: read T, b: read T) bool {
    return a.eq(b);
}

fn main() {
    let equal = same(21, 21);
}
```

## Mémoire et collections

### Examiner la disposition en mémoire

Le compilateur calcule la taille (`SIZE`) et l’alignement requis (`ALIGN`) en octets. Ici, un pixel occupe trois octets et peut commencer à n’importe quel octet. Les deux vérifications réussissent, d’où le code de sortie **0**.

<!-- corbo layout exit=0 -->
```rust
struct Pixel {
    red: u8;
    green: u8;
    blue: u8;
}

fn main() i64 {
    let bytes: usize = Pixel::SIZE * 10;
    if bytes == 30 && Pixel::ALIGN == 1 {
        return 0;
    }
    return 1;
}
```

### Quand faut-il prévoir une capacité de région ?

Corbo utilise automatiquement la **datastack**. Pour un tableau de taille fixe comme `[i64; 3]`, le compilateur sait déjà combien d’octets réserver. Aucune annotation n’est nécessaire.

Un `Vector<i64>` démarre vide et peut grandir. Son descripteur a une taille fixe, mais combien d’éléments pourra-t-il accueillir ? Le développeur fixe cette capacité à la compilation.

- `#(datastack: region_size = 1K)` fixe la capacité par défaut à **1 024 octets par région de croissance**. Deux vecteurs ont chacun leur réserve. La taille totale de la datastack reste indépendante de ce réglage.
- `#(stack_region: max_size = 1K)` fixe une capacité locale pour les créations dans un bloc. Elle a priorité sur la valeur par défaut. L’[exemple des points](#construire-un-point-dans-un-vecteur) utilise uniquement cette annotation.

Chaque exemple est un programme autonome. Ceux qui créent du stockage extensible doivent donc préciser une capacité. Dans un même programme, une seule valeur par défaut peut couvrir plusieurs collections. Sans capacité applicable, le compilateur signale `E0604`.

Consultez la [gestion de la mémoire](specs/MEMORY_ALLOCATION.md), la [configuration des régions](specs/MEMORY_ALLOCATION.md#442-configuration) et le [passage de la mémoire virtuelle à la mémoire physique](specs/MEMORY_ALLOCATION.md#411-virtual-reservation-and-on-demand-page-commitment).

### Limiter un vecteur

Le [programme complet](examples/collections/budget/main.crb) réserve une région
de 1 Kio pour les éléments. À 8 octets par `i64`, elle peut contenir **128 entiers**. Le vecteur commence vide. Chaque appel à
`push` ajoute un entier dans cette région.

<!-- corbo vector exit=36 -->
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

Dépasser la capacité de la région arrête le programme.
Les valeurs sont `10`, `12` et `14`. Le programme retourne leur somme, **36**.

### Construire un point dans un vecteur

`Vector` déclare `alias push = new`. Les arguments de `push` sélectionnent le constructeur de `Point`. Le point est construit directement dans son emplacement. La somme de ses coordonnées vaut **42**.

<!-- corbo storage exit=42 -->
```rust
use std::Vector;

struct Point {
    x: i64;
    y: i64;

    new(x: read i64, y: read i64) {
        self.x = x;
        self.y = y;
    }
}

fn main() i64 {
    #(stack_region: max_size = 1K)
    {
        let points = Vector<Point>::new();
        points.push(17, 25);
        let point := points[0];
        return point.x + point.y;
    }
}
```

### Libérer un emplacement pour le réutiliser

La fin de `item` libère l’accès à l’emplacement zéro. Le pool conserve le compteur et sa valeur modifiée. Une seconde acquisition retrouve **42**.

<!-- corbo pool exit=42 -->
```rust
use std::collections::Pool;

#(datastack: region_size = 4K)
struct Counter {
    n: i64;

    new(n: read i64) {
        self.n = n;
    }

    pub fn bump(self) {
        self.n += 1;
    }

    pub fn value(self: read) i64 {
        let result = self.n;
        return result;
    }
}

fn main() i64 {
    let pool = Pool<Counter>::new();
    pool.insert(40);

    {
        let item = pool.get(0);
        item.bump();
        item.bump();
    }

    let again = pool.get(0);
    return again.value();
}
```

### Remplacer une valeur par sa clé

`HashMap` utilise les méthodes `hash` et `eq` de la clé. La seconde insertion de `"red"` met à jour son entrée. `get` retourne une `Option` contenant **42**.

<!-- corbo map exit=42 -->
```rust
use std::collections::HashMap;
use std::Option;

#(datastack: region_size = 4K)
fn main() i64 {
    let scores = HashMap<str, i64>::new();
    scores.insert("red", 20);
    scores.insert("red", 42);

    match scores.get("red") {
        Option::Some(n) => {
            let score = n;
            return score;
        },
        Option::None => { return 1; }
    }
}
```

### Découper du texte

Dans [cet exemple](examples/basics/range/main.crb), `é` occupe deux octets
en UTF-8. L'intervalle commence à l'octet 3 et s'arrête avant l'octet 5.

<!-- corbo slice exit=0 -->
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

`accent` utilise les octets de `text` sans les copier.
Couper `é` avec `text[3..4]` arrêterait le programme. À la fin du bloc,
`text` retrouve la totalité de ses octets. On peut alors ajouter `!`.
Le programme retourne **0** si les deux longueurs sont correctes.

### Transformer les éléments à la demande

`next` fournit les éléments un par un. `map` convertit les minutes en secondes à la demande. Le premier appel retourne **180**.

<!-- corbo iter exit=180 -->
```rust
use std::{Handle, Option};
use std::iter::iter;

struct Countdown {
    n: i64;

    new() {
        self.n = 3;
    }

    pub fn next(self) Option<i64> {
        if self.n == 0 {
            return None;
        }
        let value = self.n;
        self.n -= 1;
        return Some(value);
    }
}

fn main() i64 {
    let source = Countdown::new();
    let items = iter<i64, Countdown>(Handle::new(source));
    let seconds = items.map(|n: i64| { n * 60 });
    let first = seconds.next()?.return(1);
    return first;
}
```

## Asynchronisme et threads

### Acquérir un seul champ

Le type `Batch` contient un vecteur et un nombre à ajouter à son premier
élément. Pendant qu'un Future détient le vecteur, l'appelant peut encore
modifier le nombre.

<!-- corbo batch exit=42 -->
```rust
use std::Vector;
use std::babi;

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

async fn process() i64 {
    let batch = Batch::new();
    let pending = fill(batch);

    batch.bias = 2;
    pending.await;

    return batch.values[0] + batch.bias;
}

fn main() i64 {
    let task = babi::spawn(process());
    return task.join();
}
```

Babi exécute `process()`, qui possède le lot. La création de `pending`
confie seulement `batch.values` à `fill`. Le champ `bias` reste disponible.
Dans `process`, `pending.await` termine le travail et restitue le vecteur.
Dans `main`, `task.join()` récupère le résultat de la tâche lancée par Babi.
Le programme retourne **42**.

Essayez de lire le vecteur avant `pending.await`. Le compilateur refuse
l'accès. Ce [test négatif](stdlib/tests/negative/partial_masked.crb) vérifie
la même règle avec une seconde écriture.

### Lancer deux tâches

[Ce programme](examples/async/workers/main.crb) confie deux tâches à
Babi avant d'attendre leurs résultats. Chaque tâche cède la main une fois
puis retourne `21`.

<!-- corbo workers exit=42 -->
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

### Attendre un délai dans un bloc asynchrone

Babi accepte un bloc asynchrone anonyme. Dans ce bloc, `.await` consomme le Future produit par `sleep`. Ensuite, `?.return(1)` traite un échec du minuteur. En cas de succès, le résultat vaut **42**.

<!-- corbo block exit=42 -->
```rust
use std::babi;
use std::time::Duration;
use std::time::asyn::sleep;

fn main() i64 {
    let task = babi::spawn({
        let delay = Duration::from_millis(2);
        sleep(delay).await?.return(1);
        return 42;
    });

    return task.join();
}
```

### Libérer un verrou en fin de bloc

`MutexState` protège une valeur `send` existante, y compris une structure sans méthode `clone`. `counter.clone()` partage le verrou. La sortie du bloc de la garde libère le verrou. La seconde acquisition lit alors **42**. Utilisez `std::sync` pour l’accès bloquant et `std::sync::asyn` pour l’accès asynchrone.

<!-- corbo mutex exit=42 -->
```rust
use std::sync::asyn::MutexState;
use std::babi;

async fn update() i64 {
    let value = 40;
    let state = MutexState<i64>::new(value);
    let counter = state.mutex();

    {
        let guard = counter.lock().await;
        let number := guard.deref();
        number += 2;
    }

    let guard = counter.lock().await;
    return guard.deref() + 0;
}

fn main() i64 {
    let job = babi::spawn(update());
    return job.join();
}
```

Une structure peut posséder la valeur protégée et l’état du mutex. Découvrez comment [Table protège son dispatcher](specs/STORAGE.md#protecting-a-sibling-field) tout en laissant ses autres champs accessibles.

### Exécuter une fermeture sur un thread dédié

`thread::spawn` reçoit une fermeture synchrone. Les données capturées doivent pouvoir passer d’un thread à l’autre. `join()` attend la fin du thread et retourne **42**.

<!-- corbo thread exit=42 -->
```rust
use std::thread;

fn main() i64 {
    let base = 40;
    let worker = thread::spawn(|| {
        return base + 2;
    });

    return worker.join();
}
```

### Garder un type sur son thread

**Refusé · E0309** — Les types sont `send` par défaut. `Local` exclut le transfert avec `!send`. Le contrat suffit à interdire cet appel, même si le corps de `dispatch` est vide.

<!-- corbo local error=E0309 -->
```rust
struct Local: !send {
    new() {}
}

#(type: T)
fn dispatch(item: retain send T) {}

fn main() {
    dispatch(Local::new());
}
```

### Vider un canal borné

Le canal contient deux éléments. Après la fermeture de l’émetteur, le destinataire peut encore lire les deux valeurs en attente. Leur somme vaut **42**.

<!-- corbo chan exit=42 -->
```rust
use std::sync::channel::Channel;

fn main() i64 {
    let sender = Channel<i64>::open(2)?.return(1);
    let receiver = sender.endpoint();

    sender.send(40)?.return(2);
    sender.send(2)?.return(3);
    sender.close();

    let a = receiver.recv()?.return(4);
    let b = receiver.recv()?.return(5);
    return a + b;
}
```

[Channel::open](stdlib/src/sync/channel/channel.crb) est une méthode statique publique.
Elle retourne un `Result`, car une capacité nulle provoque l’erreur `ChannelError::InvalidCapacity`.
En cas de succès, elle appelle le constructeur privé `new` avec le handle du canal natif.

## Fichiers et code natif

### Fermer un fichier avant de le supprimer

Exécutez cet exemple dans un répertoire accessible en écriture. `CREATE_NEW` échoue si `corbo-demo.tmp` existe déjà. La fin du bloc ferme le fichier créé avant sa suppression. Le programme retourne **0** en cas de succès.

<!-- corbo file exit=0 -->
```rust
use std::io::{File, FileMode, FilePerm};

fn main() i64 {
    {
        let mode = FileMode::READ_WRITE | FileMode::CREATE_NEW;
        let file = File::create("corbo-demo.tmp", mode, FilePerm::DefaultMode)?.return(1);
        let info = file.stats()?.return(2);
        if info.size() != 0 {
            return 3;
        }
    }

    File::delete("corbo-demo.tmp")?.return(4);
    return 0;
}
```

### Utiliser une adresse native dans `unchecked`

`addrof` expose l’adresse de `count` dans `unchecked`. Le bloc C++ modifie cet entier sur place et le porte à **42**. Il appartient au développeur de respecter le type, les bornes et la durée de validité de l’adresse.

<!-- corbo native exit=42 -->
```rust
fn main() i64 {
    let count: i64 = 40;

    unchecked {
        let p = addrof(count);
        @c++(includes={"stdint.h"}) {
            *static_cast<int64_t*>(${p}) += 2;
        }
    }

    return count;
}
```

### Observer la destruction

`clean` s’exécute à la destruction de chaque rapport. Le bloc intérieur se termine en premier. Le programme affiche donc `2` puis `1` sur deux lignes.

<!-- corbo clean exit=0 stdout=2\n1\n -->
```rust
struct Report {
    code: i64;

    new(code: read i64) {
        self.code = code;
    }

    fn clean(self) {
        let code = self.code;
        unchecked {
            @c++(includes={"stdio.h"}) {
                printf("%lld\n", static_cast<long long>(${code}));
            }
        }
    }
}

fn main() {
    let outer = Report::new(1);
    {
        let inner = Report::new(2);
    }
}
```

## Lire les spécifications

Après le [guide unifié](specs/RULES.md), consultez les [sept règles fondamentales](specs/RULES_REVISION.md), les
[acquisitions partielles](specs/PARTIAL_RESOURCES.md) et les
[contrats de retour](specs/RETURN_CONTRACTS.md). Consultez la
[grammaire](compiler/src/corbo.ebnf), les [étapes du compilateur](docs/stages/README.md)
et le [suivi de leur implémentation](compiler/README.md#compiler-pipeline-checklist).

## Explorer la bibliothèque

| Question | Guide | Exemple |
| --- | --- | --- |
| Où grandit un vecteur ? | [Collections](docs/guides/COLLECTIONS_API.md) | [Destruction des éléments](stdlib/tests/vector_cleanup.crb) |
| Comment extraire une partie d'une chaîne ? | [Bornes UTF-8](docs/guides/UTF8_STRINGS-fr.md) | [Intervalles imbriqués](stdlib/tests/string_range.crb) |
| Comment réutiliser un flux après la lecture tamponnée ? | [Fichiers](docs/guides/FILE-fr.md) | [Tampon](stdlib/tests/buffered_file.crb) |
| Comment préparer une lecture et une écriture en parallèle ? | [Réseau](docs/guides/NETWORKING.md) | [Connexion TCP](stdlib/tests/tcp_split.crb) |
| Quand choisir Babi ou un thread dédié ? | [Exécution asynchrone](docs/guides/ASYNC_API-fr.md) | [Babi](stdlib/tests/babi.crb) |
| Comment propager un échec ? | [Résultats](docs/guides/RESULTS-fr.md) | [Minuterie](stdlib/tests/async_timer.crb) |

## Contribuer à la bibliothèque

Depuis la racine du dépôt, vérifiez que les exemples sont identiques dans les deux langues, exécutez les programmes valides et contrôlez les diagnostics attendus. Lancez ensuite les tests ciblés de la bibliothèque et vérifiez sa documentation générée.

```sh
cargo build --release --locked
python3 scripts/check_readme.py --compiler target/release/corboc
python3 stdlib/tests/run.py --compiler target/release/corboc vector partial string_range babi
python3 scripts/stdlib_docs.py --check
```

Consultez le [guide de contribution](CONTRIBUTING.md) et la
[matrice de vérification](docs/VERIFICATION_MATRIX-fr.md). La version
précédente reste accessible avec le [tag pre-consolidation](https://github.com/omework/corbo-lang/tree/pre-consolidation).

## Licences

[MIT](LICENSE-MIT) ou [Apache-2.0](LICENSE-APACHE). La bibliothèque conserve
les [mentions des tiers](stdlib/THIRD_PARTY_NOTICES.txt).
