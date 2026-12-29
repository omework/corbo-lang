# Canaux et mutex

[English](CHANNELS.md) · [Source](../../stdlib/src/sync/channel/channel.crb)

`Channel<i64>::open(2)` crée une file bornée. Une capacité nulle est
invalide. `endpoint()` donne accès au même canal. `send(value)` lit
l'entier et laisse la valeur à l'appelant, même si le canal est fermé.
Après `close()`, `recv()` restitue les éléments dans l'ordre d'envoi
puis retourne `Option::None`.

Les canaux transportent des entiers. Importez `std::sync::asyn::channel::Channel`
pour les envois et réceptions asynchrones.

Un mutex protège toute valeur `send`. Créez `let state = MutexState<T>::new(value);`
puis `let mutex = state.mutex();`. `mutex.clone()` partage le même verrou.
Utilisez `std::sync::MutexState` avec `mutex.lock()`, ou `std::sync::asyn::MutexState`
avec `mutex.lock().await`. Appelez les méthodes sur la garde ou écrivez
`let item := guard.deref();`. La restitution précède le déverrouillage.
La valeur revient à son propriétaire initial à la fin de `state`.

Voir les [tests synchrones](../../stdlib/tests/sync.crb) et
[asynchrones](../../stdlib/tests/async_sync.crb).
