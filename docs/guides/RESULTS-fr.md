# Résultats et valeurs facultatives

[English](RESULTS.md) · [Result](../../stdlib/src/result.crb) · [Option](../../stdlib/src/option.crb)

Importez `std::{Result,Option}` pour nommer les types. Les expressions
peuvent utiliser directement `Ok`, `Err`, `Some` et `None`. Une déclaration
locale du même nom reste prioritaire.

Une opération qui peut échouer sans
produire de donnée utilise `Result<(),E>` et `Result::Ok(())`. `Option<T>`
indique une absence normale. En HTTP, une fin de flux propre donne
`Result::Ok(Option::None)`.

`?` propage un échec compatible. Le changement de type d'erreur reste
explicite. Dans `main`, `Instant::now()?.return(1)` fournit l'instant ou
termine la fonction avec le code 1. `match` permet de distinguer les
issues. Les sorties anticipées conservent le nettoyage et la restitution.

[Minuterie](../../stdlib/tests/async_timer.crb) · [Lecture HTTP](../../stdlib/tests/http_outcomes.crb)
