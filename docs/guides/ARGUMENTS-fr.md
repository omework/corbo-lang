# Arguments du programme

[English](ARGUMENTS.md) · [Source](../../stdlib/src/env/args.crb)

Traitez le résultat de `std::env::args()`. Vérifiez l'indice avec `len()`
puis utilisez `byte_len(index)` pour préparer une zone de sortie initialisée.
`read(index, output)` retourne un nombre d'octets. `ArgsError` distingue
une liste indisponible, un texte UTF-8 invalide, un indice hors limites
et un tampon trop court.

Le [test](../../stdlib/tests/process.crb) vérifie que l'échec sur un tampon
trop court préserve l'octet initial.
