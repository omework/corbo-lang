# Chaînes et intervalles UTF-8

[English](UTF8_STRINGS.md) · [Source](../../stdlib/src/string.crb)

`String` possède ses octets UTF-8 dans une région bornée. `len()` et
`byte_len()` comptent les octets. Pour `"éX"`, l'intervalle `[0..2]`
contient le caractère é. La borne de fin est exclue.

`text[0..2]` appelle `text.range(0, 2)`. La chaîne résultante garde le même
stockage, avec des bornes réduites et un accès en lecture. La fin de cette
acquisition restitue l'accès à la chaîne initiale. Un nouvel intervalle
part du début de la sélection courante.

`text[0..1]` coupe é en deux et arrête le programme. Avec
`text.slice(0, 1)`, l'appelant reçoit l'erreur récupérable
`SliceError::NotCharBoundary`. Une réussite donne accès aux octets.
`text.split` conserve la sélection pendant l'itération. Le morceau courant
doit être restitué avant de demander le suivant.

[Tests des bornes](../../stdlib/tests/string_range.crb) · [Découpage](../../stdlib/tests/string_split.crb)
