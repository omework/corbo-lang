# Compteurs mémoire

[English](RUNTIME_METRICS.md) · [Source](../../stdlib/src/runtime/metrics/metrics.crb)

`std::runtime::metrics::memory_stats()` relève trois compteurs en octets
pour le processus. `reserved()` mesure la réservation virtuelle, `committed()`
les pages engagées et `occupied()` les données initialisées comptabilisées.

Une séquence de capacité 64 Kio qui contient trois octets contribue pour
trois octets de données. Le descripteur est compté séparément. D'autres
valeurs peuvent vivre au même moment et modifier les compteurs. Voir
l'[exemple](../../stdlib/tests/process.crb).
