# Futures locaux, Babi et threads

[English](ASYNC_API.md) · [Babi](../../stdlib/src/babi/launch.crb) · [Threads](../../stdlib/src/thread/worker.crb)

L'appel d'une fonction asynchrone acquiert les arguments immédiatement.
Le corps démarre quand l'exécution du Future est demandée. Une suspension
préserve les portées actives. Dans une fonction asynchrone, `.await`
consomme le Future. En code synchrone, appelez `.join()` sur le descripteur
de la tâche lancée par Babi. La restitution concerne
les acquisitions que le résultat ne transporte plus.

Un Future ne possède pas de méthode `join()`. Si une fonction a besoin du
résultat, déclarez-la `async` et utilisez `.await`. Répétez cette étape pour
chaque appelant qui attend un résultat. Au point d’entrée synchrone, lancez
la tâche avec Babi et appelez `join()` sur le handle obtenu.

```corbo
use std::babi;

async fn task() i64 {
    yield;
    return 40;
}

async fn application() i64 {
    let value = task().await;
    return value + 2;
}

fn main() i64 {
    let worker = babi::spawn(application());
    return worker.join();
}
```

Un Future local peut garder des données `!send`. Pour planifier un travail
transférable, utilisez `babi::spawn(task())`. `babi::spawn_blocking` permet
de déporter un travail bloquant. Attendez son Future avec `.await`. `thread::spawn(work)` crée un thread dédié.
Babi démarre à la demande. Le choix du fournisseur se fait au lancement.

Le lancement demande un travail en `retain send` et un résultat transférable.
Un échec de lancement est fatal. Si le programme n’attend pas explicitement
la fin du travail lancé, la destruction du descripteur attend cette fin et
détruit le résultat inutilisé, y compris en cas d’erreur. Cela vaut aussi
à la sortie de `main`. Signalez l’arrêt des tâches longues avant de quitter
leur portée. Un Future local jamais démarré reste inactif.
Voir le [test de fin implicite](../../stdlib/tests/babi_required.crb).

[Exemples Babi](../../stdlib/tests/babi.crb) · [Threads](../../stdlib/tests/thread_spawn.crb) · [Canaux](CHANNELS-fr.md)
