# Données binaires et durées

[English](BINARY_AND_TIME_API.md)

Choisissez l'ordre des octets dans [std::encoding::binary](../../stdlib/src/encoding/binary/orders.crb).
`read_u32` lit une sélection d'octets. `write_u32` écrit dans une zone
déjà initialisée et retourne le nombre d'octets écrits. La réservation
d'une région ne suffit pas à initialiser son contenu. L'[exemple Base64](../../stdlib/tests/base64.crb)
prépare quatre octets de sortie pour trois octets d'entrée.

`Duration::from_millis(5)` représente 5 000 000 nanosecondes.
`Instant::now()` et `elapsed()` utilisent une horloge monotone et peuvent
échouer. Pour une échéance, utilisez `Timer::after(duration)` ou
`Timer::at(deadline)`. Voir l'[attente asynchrone](../../stdlib/tests/async_timer.crb).
