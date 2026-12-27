# Fichiers et tampons

[English](FILE.md) · [File](../stdlib/src/io/file.crb)

`File::open` ouvre un chemin selon le mode demandé. `File::create` permet
de préciser les permissions. `read` et `write` utilisent la position courante.
`read_at` et `write_at` prennent un décalage en octets. Vérifiez le nombre
d'octets réellement transférés. Seule la partie initialisée de `[u8]` est
accessible.

`BufWriter<FileError,File>::new(Handle::new(file))` confie temporairement
le fichier au tampon. Appelez `flush()` pour traiter une éventuelle erreur
avant de sortir du bloc. Le fichier redevient disponible à la fin de
l'acquisition. Un lecteur peut avoir lu plus loin que le dernier octet
fourni à l'appelant.

[Exemple complet](../stdlib/tests/buffered_file.crb) · [Version asynchrone](../stdlib/tests/async_buffered.crb)
