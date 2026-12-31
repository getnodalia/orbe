// SPDX-License-Identifier: MIT
//! Work shared between the processor's cores.

use std::sync::{Mutex, PoisonError};
use std::thread;

/// Most threads that share one piece of work.
const MOST: usize = 16;

/// How many threads [`share`] uses at most, the caller's included.
pub fn workers() -> usize {
    thread::available_parallelism().map_or(1, |n| n.get().min(MOST))
}

/// Does `work` for each of `jobs`, on as many threads as there are cores and jobs, and returns once
/// all are done. Jobs are taken in order; which thread takes one is not settled, so what a job does
/// must not depend on the others.
pub fn share<T: Send>(jobs: Vec<T>, work: impl Fn(T) + Sync) {
    let hands = workers().min(jobs.len());
    let queue = Mutex::new(jobs.into_iter());
    let next = || queue.lock().unwrap_or_else(PoisonError::into_inner).next();
    let run = || {
        while let Some(job) = next() {
            work(job);
        }
    };
    thread::scope(|s| {
        for _ in 1..hands {
            // Without another thread this one does it all.
            if thread::Builder::new().spawn_scoped(s, run).is_err() {
                break;
            }
        }
        run();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_job_is_done_once() {
        let mut done = vec![0u32; 1000];
        share(done.iter_mut().enumerate().collect(), |(i, d)| {
            *d += i as u32;
        });
        assert!(done.iter().enumerate().all(|(i, d)| *d == i as u32));
        share(Vec::<u8>::new(), |_| panic!("no jobs"));
    }
}
