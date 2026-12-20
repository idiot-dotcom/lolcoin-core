use lolcoin_storage::lab::Node;
use lolcoin_storage::Error;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
pub struct Poll {
    pub network: [u8; 32],
    pub start: u64,
    pub port: u16,
    pub known: [u8; 32],
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Snapshot {
    pub network: [u8; 32],
    pub start: u64,
    pub tip: [u8; 32],
    pub ports: Vec<u16>,
    #[serde(with = "serde_bytes")]
    pub blocks: Vec<u8>,
    #[serde(with = "serde_bytes")]
    pub pending: Vec<u8>,
}

impl Poll {
    pub fn new(node: &Node, known: Option<[u8; 32]>) -> Self {
        let tip = node.store.chain().checkpoint();
        Poll {
            network: tip.network,
            start: node.start,
            port: node.port,
            known: known.unwrap_or(tip.tip),
        }
    }

    pub fn answer(self, node: &Node, ports: Vec<u16>) -> Result<Option<Snapshot>, Error> {
        let tip = node.store.chain().checkpoint();
        if self.network != tip.network || self.start != node.start {
            return Ok(None);
        }
        let blocks = if self.known != tip.tip {
            let Some(history) = node.history()? else {
                return Ok(None);
            };
            history
        } else {
            Vec::new()
        };
        Ok(Some(Snapshot {
            network: tip.network,
            start: node.start,
            tip: tip.tip,
            ports,
            blocks,
            pending: node.transactions(),
        }))
    }
}
