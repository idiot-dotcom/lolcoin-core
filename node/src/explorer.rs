//! Local line protocol. JSON values are integers and fixed-width hex only.
use lolcoin_storage::lab::Node;
use std::fmt::Write;

fn hex(hash: &[u8; 32]) -> String {
    let mut out = String::with_capacity(64);
    for byte in hash {
        write!(out, "{byte:02x}").expect("string write");
    }
    out
}

pub fn show(node: &Node, height: &str, offset: &str) {
    let (Ok(height), Ok(offset)) = (height.parse::<u64>(), offset.parse::<usize>()) else {
        println!("block-error invalid arguments");
        return;
    };
    let tip = node.store.chain().checkpoint();
    let page = match node.block_page(height, offset) {
        Ok(Some(page)) => page,
        Ok(None) => {
            println!("block-error unavailable");
            return;
        }
        Err(_) => {
            println!("block-error storage");
            return;
        }
    };
    let header = page.header;
    let mut ids = String::new();
    for (i, id) in page.ids.iter().enumerate() {
        if i != 0 {
            ids.push(',');
        }
        write!(ids, "\"{}\"", hex(id)).expect("string write");
    }
    println!(
        concat!(
            "block {{\"height\":{},\"hash\":\"{}\",\"previous\":\"{}\",",
            "\"network\":\"{}\",\"tip\":\"{}\",\"confirmations\":{},",
            "\"timestamp\":{},\"merkle_root\":\"{}\",\"reward_atoms\":{},",
            "\"transfers\":{},\"offset\":{},\"txids\":[{}]}}"
        ),
        height,
        hex(&header.hash()),
        hex(&header.previous_hash),
        hex(&tip.network),
        hex(&tip.tip),
        tip.height - height + 1,
        header.timestamp,
        hex(&header.root),
        page.reward,
        page.transfers,
        offset,
        ids
    );
}
