//! Local, bounded CPU search. All candidates still go through append_at.
use super::{Chain, Error, Hash, Output, HEADER_SIZE};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub struct Search {
    pub attempts: u64,
    pub elapsed: Duration,
    pub target: Hash,
    pub workers: usize,
}

impl Search {
    /// Relative PoW difficulty for display only. Never used in validation.
    pub fn difficulty(&self) -> f64 {
        let value = |bytes: Hash| {
            let mut total = 0.0;
            for byte in bytes {
                total = total * 256.0 + f64::from(byte);
            }
            total
        };
        value(crate::genesis::DEVNET_POW_LIMIT) / value(self.target).max(1.0)
    }
}

pub fn worker_limit() -> usize {
    let available = std::thread::available_parallelism();
    available.map_or(1, |n| n.get().min(16))
}

impl Chain {
    pub fn search(
        &self,
        time: u64,
        payout: &Output,
        batch: &[&[u8]],
        workers: usize,
    ) -> Result<(Vec<u8>, Search), Error> {
        if !(1..=worker_limit()).contains(&workers) {
            return Err(Error::Size);
        }
        let (mut block, mut header) = self.template(time, payout, batch)?;
        let target = self.history.target().map_err(Error::Header)?;
        let winner = AtomicU64::new(u64::MAX);
        let attempts = AtomicU64::new(0);
        let start = Instant::now();
        std::thread::scope(|scope| {
            for lane in 0..workers {
                let mut job = header.clone();
                let winner = &winner;
                let attempts = &attempts;
                scope.spawn(move || {
                    let mut count = 0;
                    for nonce in (lane as u64..100_000).step_by(workers) {
                        if winner.load(Ordering::Relaxed) != u64::MAX {
                            break;
                        }
                        job.nonce = nonce;
                        count += 1;
                        if job.hash() <= target {
                            winner.fetch_min(nonce, Ordering::Relaxed);
                            break;
                        }
                    }
                    attempts.fetch_add(count, Ordering::Relaxed);
                });
            }
        });
        let elapsed = start.elapsed();
        header.nonce = winner.into_inner();
        if header.nonce == u64::MAX {
            return Err(Error::Header(super::super::Error::AttemptsExhausted));
        }
        block[..HEADER_SIZE].copy_from_slice(&header.encode());
        let stats = Search {
            attempts: attempts.into_inner(),
            elapsed,
            target,
            workers,
        };
        Ok((block, stats))
    }
}
