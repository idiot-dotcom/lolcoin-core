//! Bounded header preflight. A successful preview never authorizes a UTXO update.
use super::{branches::block_work, Chain, Hash, Header, HEADER_SIZE};
use crate::chain::MEDIAN_WINDOW;
use num_bigint::BigUint;

#[derive(Clone)]
pub struct Preview {
    base: u64,
    anchor: Hash,
    recent: Vec<Header>,
    height: u64,
    work: BigUint,
    active: BigUint,
}

impl Chain {
    pub fn header_bytes(&self, height: u64) -> Option<[u8; HEADER_SIZE]> {
        let i = usize::try_from(height).ok()?;
        self.history.headers.get(i).map(Header::encode)
    }

    /// Compare only suffix work, since the shared prefix cancels.
    pub fn preview(&self, base: u64, limit: u64) -> Option<Preview> {
        let height = self.history.height();
        if height.checked_sub(base)? > limit {
            return None;
        }
        let headers = &self.history.headers;
        let end = usize::try_from(base).ok()?.checked_add(1)?;
        let recent = headers[end.saturating_sub(MEDIAN_WINDOW)..end].to_vec();
        let mut active = BigUint::default();
        for h in base..height {
            let target = super::super::Chain::target_at(h, &headers[h as usize]).ok()?;
            active += block_work(target);
        }
        Some(Preview {
            base,
            anchor: headers[end - 1].hash(),
            recent,
            height: base,
            work: BigUint::default(),
            active,
        })
    }
}

impl Preview {
    pub fn push(&mut self, bytes: &[u8], now: u64) -> Option<Hash> {
        if bytes.len() != HEADER_SIZE {
            return None;
        }
        let (header, target) =
            super::super::Chain::verify_header(&self.recent, self.height, bytes, now, 2).ok()?;
        self.height = self.height.checked_add(1)?;
        let hash = header.hash();
        if self.recent.len() == MEDIAN_WINDOW {
            self.recent.remove(0);
        }
        self.recent.push(header);
        self.work += block_work(target);
        Some(hash)
    }

    /// Refresh active work only while the original shared anchor is valid.
    pub fn refresh(&mut self, chain: &Chain, limit: u64) -> Option<()> {
        if chain.hash_at(self.base)? != self.anchor {
            return None;
        }
        self.active = chain.preview(self.base, limit)?.active;
        Some(())
    }

    pub fn candidate_work(&self) -> &BigUint {
        &self.work
    }

    pub fn heavier(&self) -> bool {
        self.work > self.active
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devnet::v2::Origin;
    use crate::genesis::DEVNET_POW_LIMIT;

    #[test]
    fn preflight_rejects_wrong_context_without_moving_the_tip() {
        let mut chain = Chain::start(Origin::Closed).unwrap();
        let before = chain.checkpoint();
        let mut preview = chain.preview(0, 128).unwrap();
        assert!(!preview.heavier());
        let mut header = Header {
            version: 2,
            previous_hash: before.tip,
            root: [1; 32],
            timestamp: 60,
            nonce: 0,
        };
        let good = header.clone().mine(DEVNET_POW_LIMIT, 100_000).unwrap();
        assert!(preview.push(&good.encode()[..83], 60).is_none());
        while header.hash() <= DEVNET_POW_LIMIT {
            header.nonce += 1;
        }
        assert!(preview.push(&header.encode(), 60).is_none());
        header.timestamp = 0;
        let old = header.mine(DEVNET_POW_LIMIT, 100_000).unwrap();
        assert!(preview.push(&old.encode(), 60).is_none());
        assert_eq!(preview.push(&good.encode(), 60), Some(good.hash()));
        assert!(preview.push(&good.encode(), 60).is_none());
        assert!(preview.heavier());
        assert_eq!(chain.checkpoint(), before);

        // Refreshing a cached fork must include new local work and reject
        // another network, even when its genesis is at the same height.
        let lab = Chain::new().unwrap();
        assert!(preview.refresh(&lab, 128).is_none());
        chain.history.headers.push(good);
        assert!(preview.refresh(&chain, 0).is_none());
        preview.refresh(&chain, 128).unwrap();
        assert!(!preview.heavier());
    }
}
