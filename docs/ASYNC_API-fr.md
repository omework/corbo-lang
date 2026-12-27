# Futures locaux, Babi et threads

[English](ASYNC_API.md) · [Babi](../stdlib/src/babi/launch.crb) · [Threads](../stdlib/src/thread/worker.crb)

L'appel d'une fonction asynchrone acquiert les arguments immédiatement.
Le corps démarre quand l'exécution du Future est demandée. Une suspension
préserve les portées actives. `.await` dans une fonction asynchrone et
`.join()` en code synchrone consomment le Future. La restitution concerne
les acquisitions que le résultat ne transporte plus.

Un Future local peut garder des données `!send`. Pour planifier un travail
transférable, utilisez `babi::spawn(task())`. `babi::spawn_blocking` permet
de déporter un travail bloquant. `thread::spawn(work)` crée un thread dédié.
Babi démarre à la demande. Le choix du fournisseur se fait au lancement.

Le lancement demande un travail en `retain send` et un résultat transférable.
Un échec de lancement est fatal. La destruction du descripteur de complétion
ne force pas l'attente. Attendez explicitement les travaux qui doivent finir
avant la sortie de `main`.

[Exemples Babi](../stdlib/tests/babi.crb) · [Threads](../stdlib/tests/thread_spawn.crb) · [Canaux](CHANNELS-fr.md)
