//! Local transport limits. These do not change block or transaction validity.

use libp2p::{connection_limits, PeerId};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

pub const PEERS: usize = 8;
pub const REQUEST_BYTES: u64 = 16 * 1024;
// One full framed page, pending transactions and CBOR metadata.
pub const RESPONSE_BYTES: u64 = 1_300_000;

pub fn connections() -> connection_limits::Behaviour {
    let config = connection_limits::ConnectionLimits::default()
        .with_max_pending_incoming(Some(4))
        .with_max_pending_outgoing(Some(4))
        .with_max_established(Some(PEERS as u32))
        .with_max_established_incoming(Some(6))
        .with_max_established_per_peer(Some(1));
    connection_limits::Behaviour::new(config)
}

/// Keep the global window even when a remote drops and replaces its identity.
#[derive(Default)]
pub struct Budget {
    recent: VecDeque<Instant>,
    peers: HashMap<PeerId, VecDeque<Instant>>,
    dials: [Option<Instant>; 32],
    polls: HashMap<PeerId, Instant>,
}

fn expire(times: &mut VecDeque<Instant>, now: Instant) {
    while let Some(time) = times.front() {
        if now.duration_since(*time) < Duration::from_secs(1) {
            break;
        }
        times.pop_front();
    }
}

impl Budget {
    pub fn allow(&mut self, peer: PeerId, now: Instant) -> bool {
        expire(&mut self.recent, now);
        if self.recent.len() >= 24 {
            return false;
        }
        let times = self.peers.entry(peer).or_default();
        expire(times, now);
        if times.len() >= 4 {
            return false;
        }
        times.push_back(now);
        self.recent.push_back(now);
        true
    }

    /// Pace actual sends, including after a delayed timer. At most three
    /// sends per second per connected peer, even during catch-up.
    pub fn poll(&mut self, peer: PeerId, active: bool, now: Instant) -> bool {
        let delay = Duration::from_millis(if active { 350 } else { 800 });
        let elapsed = self.polls.get(&peer).map(|last| now.duration_since(*last));
        if elapsed.is_some_and(|time| time < delay) {
            return false;
        }
        self.polls.insert(peer, now);
        true
    }

    pub fn closed(&mut self, peer: &PeerId) {
        self.polls.remove(peer);
        self.peers.remove(peer);
    }

    /// Every port, including the seed, shares the same retry delay.
    pub fn dial(&mut self, own: u16, target: u16, now: Instant) -> bool {
        if target == own || !(39000..39032).contains(&target) {
            return false;
        }
        let slot = &mut self.dials[usize::from(target - 39000)];
        if slot.is_some_and(|last| now.duration_since(last) < Duration::from_secs(4)) {
            return false;
        }
        *slot = Some(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rolling_limits_survive_peer_churn_and_expire() {
        let now = Instant::now();
        let mut budget = Budget::default();
        for _ in 0..6 {
            let peer = PeerId::random();
            for _ in 0..4 {
                assert!(budget.allow(peer, now));
            }
            assert!(!budget.allow(peer, now));
            budget.closed(&peer);
        }
        let next = PeerId::random();
        assert!(!budget.allow(next, now + Duration::from_millis(999)));
        assert!(budget.allow(next, now + Duration::from_secs(1)));
    }

    #[test]
    fn follow_up_requests_are_paced_and_return_to_idle() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let peer = PeerId::random();
        let mut budget = Budget::default();
        assert!(budget.poll(peer, false, start));
        assert!(!budget.poll(peer, true, at(349)));
        assert!(budget.poll(peer, true, at(350)));
        assert!(budget.poll(peer, true, at(700)));
        assert!(!budget.poll(peer, true, at(999)));
        assert!(!budget.poll(peer, false, at(1499)));
        assert!(budget.poll(peer, false, at(1500)));
        budget.closed(&peer);
        assert!(budget.poll(peer, false, at(1501)));
    }

    #[test]
    fn announced_ports_cannot_bypass_the_retry_delay() {
        let now = Instant::now();
        let mut budget = Budget::default();
        for target in [0, 38999, 39001, 39032, u16::MAX] {
            assert!(!budget.dial(39001, target, now));
        }
        assert!(budget.dial(39001, 39000, now));
        assert!(!budget.dial(39001, 39000, now + Duration::from_secs(3)));
        assert!(budget.dial(39001, 39031, now));
        assert!(budget.dial(39001, 39000, now + Duration::from_secs(4)));
    }
}
