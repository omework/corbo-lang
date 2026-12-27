# Canaux et mutex

[English](CHANNELS.md) · [Source](../stdlib/src/sync/channel/channel.crb)

`Channel<i64>::open(2)` crée une file bornée. Une capacité nulle est
invalide. `endpoint()` donne accès au même canal. `send(value)` lit
l'entier et laisse la valeur à l'appelant, même si le canal est fermé.
Après `close()`, `recv()` restitue les éléments dans l'ordre d'envoi
puis retourne `Option::None`.

Une garde de mutex maintient l'accès jusqu'au nettoyage. Utilisez
`get()` et `set(value)` dans sa portée. Les deux API acceptent actuellement
des entiers. Voir les [tests synchrones](../stdlib/tests/sync.crb) et
[asynchrones](../stdlib/tests/async_sync.crb).
