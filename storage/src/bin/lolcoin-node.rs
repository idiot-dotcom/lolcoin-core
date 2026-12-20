#![forbid(unsafe_code)]

use lolcoin_storage::lab::{Node, HISTORY};
use lolcoin_storage::Error;
use std::io::{BufRead, Read, Write};
use std::path::Path;

fn debug(e: impl std::fmt::Debug) -> String {
    format!("{e:?}")
}

fn export(node: &Node, path: &str) -> Result<(), String> {
    let tip = node.store.chain().checkpoint();
    let history = node.history().map_err(debug)?.ok_or("history too large")?;
    let mut file = std::fs::File::create_new(path).map_err(debug)?;
    file.write_all(b"LOL-LAB1").map_err(debug)?;
    file.write_all(&tip.network).map_err(debug)?;
    file.write_all(&node.start.to_be_bytes()).map_err(debug)?;
    file.write_all(&tip.tip).map_err(debug)?;
    file.write_all(&history).map_err(debug)?;
    file.sync_all().map_err(debug)
}

fn import(node: &mut Node, path: &str) -> Result<(), String> {
    let mut file = std::fs::File::open(path).map_err(debug)?;
    let mut header = [0; 80];
    file.read_exact(&mut header).map_err(debug)?;
    let tip = node.store.chain().checkpoint();
    if &header[..8] != b"LOL-LAB1"
        || header[8..40] != tip.network
        || header[40..48] != node.start.to_be_bytes()
    {
        return Err("wrong lab".into());
    }
    let expected = header[48..].try_into().unwrap();
    let mut data = Vec::new();
    file.take(HISTORY as u64 + 1)
        .read_to_end(&mut data)
        .map_err(debug)?;
    if data.is_empty() && expected != tip.network {
        return Err("missing blocks".into());
    }
    if !node.receive(&data, &[], expected).map_err(debug)? {
        return Err("invalid history".into());
    }
    Ok(())
}

fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.len() != 4 || args[0] != "--local-demo" {
        return Err("usage: lolcoin-node --local-demo DIR TEST_ID START_UNIX".into());
    }
    let id = args[2].parse().map_err(debug)?;
    let start = args[3].parse().map_err(debug)?;
    let mut node = Node::launch(Path::new(&args[1]), id, start)?;
    println!("local demo only, public test keys");
    node.status(0);
    for line in std::io::stdin().lock().lines() {
        let line = line.map_err(debug)?;
        let (cmd, arg) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
        match cmd {
            "quit" => break,
            "status" => {}
            "export" => export(&node, arg)?,
            "import" => import(&mut node, arg)?,
            "pay" => {
                if let Err(e) = node.pay(arg.parse().map_err(debug)?) {
                    println!("rejected {e}");
                }
            }
            "mine" => {
                let count = arg.parse::<u16>().map_err(debug)?;
                if !(1..=100).contains(&count) {
                    return Err("expected 1..100".into());
                }
                for _ in 0..count {
                    match node.mine() {
                        Ok(()) => {}
                        Err(Error::Block(e)) => {
                            println!("rejected {e:?}");
                            break;
                        }
                        Err(e) => return Err(debug(e)),
                    }
                }
            }
            _ => println!("status | mine N | pay TEST_ID | export FILE | import FILE | quit"),
        }
        node.status(0);
    }
    Ok(())
}
