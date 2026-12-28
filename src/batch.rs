//! Bounded independent work. Join every started worker even on failure,
//! and return results in submission order regardless of completion order.
use std::sync::atomic::{AtomicUsize, Ordering};

pub(crate) fn run_batch<T: Sync, R: Send>(
    jobs: &[T],
    workers: usize,
    run: impl Fn(&T) -> R + Sync,
) -> Result<Vec<R>, ()> {
    if jobs.is_empty() {
        return Ok(vec![]);
    }
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        let handles = (0..workers.max(1).min(jobs.len()))
            .map(|_| {
                let run = &run;
                let next = &next;
                std::thread::Builder::new().spawn_scoped(scope, move || {
                    let mut outcomes = vec![];
                    loop {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(job) = jobs.get(index) else {
                            break;
                        };
                        outcomes.push((index, run(job)));
                    }
                    outcomes
                })
            })
            .collect::<Vec<_>>();
        let mut results = (0..jobs.len()).map(|_| None).collect::<Vec<_>>();
        let mut failed = false;
        for handle in handles {
            match handle.ok().and_then(|worker| worker.join().ok()) {
                Some(outcomes) => {
                    for (index, outcome) in outcomes {
                        assert!(results[index].replace(outcome).is_none());
                    }
                }
                None => failed = true,
            }
        }
        if failed {
            return Err(());
        }
        Ok(results
            .into_iter()
            .map(|result| result.expect("completed batch job"))
            .collect())
    })
}
