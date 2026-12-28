# Tables de hachage

[English](HASH_MAP.md) · [Implémentation](../../stdlib/src/collections/map.crb)

`std::collections::HashMap<K,V>` attend deux méthodes sur la clé, `eq` et
`hash`. Elles lisent la clé. Deux clés égales doivent fournir le même
hachage. Les [extensions des types primitifs](../../stdlib/src/primitives)
fournissent ces méthodes. Une clé personnalisée doit les définir.

`insert` prend définitivement la clé et la valeur. Si la clé existe déjà,
la valeur est remplacée et le nombre d'entrées reste le même. `get` lit la
clé et retourne `Option<V>`. Les valeurs sont actuellement limitées aux
entiers, à `bool`, à `f32` et à `f64`. Voir les [collisions](../../stdlib/tests/map.crb)
et les [clés personnalisées](../../stdlib/tests/map_key.crb).
