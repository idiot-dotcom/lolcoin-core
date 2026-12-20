#![forbid(unsafe_code)]
//! Opt-in local v2 laboratory. No public listeners or arbitrary destination addresses.

mod demo;
mod state;

use libp2p::futures::StreamExt;
use libp2p::request_response::{self as rr, ProtocolSupport};
use libp2p::swarm::SwarmEvent;
use libp2p::{noise, tcp, yamux, Multiaddr, StreamProtocol, SwarmBuilder};
use lolcoin_storage::{Error, JournaledStore};
use state::{clock, Node, Poll, Snapshot};
use std::collections::{HashMap, HashSet};
use std::io::BufRead;
use std::path::Path;
use std::time::Duration;

fn port(s: &str) -> Result<u16, String> {
    s.parse().ok().filter(|n| (39000..39032).contains(n)).ok_or_else(|| "expected port 39000..39031".into())
}

fn local(n: u16) -> Multiaddr {
    format!("/ip4/127.0.0.1/tcp/{n}").parse().expect("loopback")
}

fn debug(e: impl std::fmt::Debug) -> String {
    format!("{e:?}")
}

fn open(path: &Path, start: u64) -> Result<JournaledStore, String> {
    let marker = path.join("lab-start");
    if path.try_exists().map_err(debug)? {
        let saved = std::fs::read(marker).map_err(debug)?;
        if saved != start.to_be_bytes() {
            return Err("different lab start".into());
        }
        let (store, recovery) = JournaledStore::open(path, clock(start)).map_err(debug)?;
        println!("recovery={recovery:?}");
        Ok(store)
    } else {
        let store = JournaledStore::create(path).map_err(debug)?;
        std::fs::write(marker, start.to_be_bytes()).map_err(debug)?;
        Ok(store)
    }
}

#[tokio::main]
async fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if !(4..=5).contains(&args.len()) || args[0] != "--local-demo" {
        return Err("usage: lolcoin-node --local-demo DIR PORT START_UNIX [SEED_PORT]".into());
    }
    let own = port(&args[2])?;
    let start = args[3].parse::<u64>().map_err(debug)?;
    if start == 0 || start > clock(0) {
        return Err("invalid lab start".into());
    }
    let seed = args.get(4).map(|s| port(s)).transpose()?;
    let store = open(Path::new(&args[1]), start)?;
    let mut node = Node { store, start, port: own, pending: Vec::new() };
    let protocol = StreamProtocol::new("/lolcoin/local/v2/draft1/1");
    let config = rr::Config::default().with_request_timeout(Duration::from_secs(8)).with_max_concurrent_streams(8);
    let behaviour = rr::cbor::Behaviour::<Poll, Option<Snapshot>>::new([(protocol, ProtocolSupport::Full)], config);
    let mut swarm = SwarmBuilder::with_new_identity()
        .with_tokio()
        .with_tcp(tcp::Config::default(), noise::Config::new, yamux::Config::default).map_err(debug)?
        .with_behaviour(|_| behaviour).map_err(debug)?
        .with_swarm_config(|cfg| cfg.with_idle_connection_timeout(Duration::from_secs(30)))
        .build();
    swarm.listen_on(local(own)).map_err(debug)?;
    let mut ports = HashMap::new();
    let mut known: HashMap<_, ([u8; 32], [u8; 32])> = HashMap::new();
    let mut busy = HashSet::new();
    let mut tick = tokio::time::interval(Duration::from_millis(800));
    let (input, mut commands) = tokio::sync::mpsc::channel(8);
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if input.blocking_send(line).is_err() { break; }
        }
    });
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => break,
            Some(command) = commands.recv() => {
                let words: Vec<_> = command.split_whitespace().collect();
                match words.as_slice() {
                    ["quit"] => break,
                    ["status"] => {}
                    ["mine", count] => {
                        if let Some(n) = count.parse::<u16>().ok().filter(|n| (1..=100).contains(n)) {
                            for _ in 0..n {
                                match node.mine() {
                                    Ok(()) => {}
                                    Err(Error::Block(e)) => { println!("rejected {e:?}"); break; }
                                    Err(e) => return Err(debug(e)),
                                }
                            }
                        } else { println!("expected 1..100"); }
                    }
                    ["pay", to] => {
                        if let Err(e) = port(to).and_then(|p| node.pay(p)) { println!("rejected {e}"); }
                    }
                    _ => println!("commands: status | mine N | pay PORT | quit"),
                }
                node.status(swarm.connected_peers().count());
            }
            _ = tick.tick() => {
                if let Some(n) = seed {
                    if n != own && !ports.values().any(|p| *p == n) && swarm.connected_peers().count() < 8 {
                        let _ = swarm.dial(local(n));
                    }
                }
                let peers: Vec<_> = swarm.connected_peers().copied().collect();
                let tip = node.store.chain().checkpoint().tip;
                for peer in peers {
                    if busy.insert(peer) {
                        let hint = known.get(&peer).copied().filter(|(ours, _)| *ours == tip).map(|(_, theirs)| theirs);
                        swarm.behaviour_mut().send_request(&peer, node.poll(hint));
                    }
                }
            }
            event = swarm.select_next_some() => match event {
                SwarmEvent::NewListenAddr { address, .. } => println!("ready {address} peer={}", swarm.local_peer_id()),
                SwarmEvent::ConnectionEstablished { peer_id, .. } => {
                    if swarm.connected_peers().count() > 8 {
                        let _ = swarm.disconnect_peer_id(peer_id);
                    }
                }
                SwarmEvent::ConnectionClosed { peer_id, num_established: 0, .. } => {
                    ports.remove(&peer_id);
                    known.remove(&peer_id);
                    busy.remove(&peer_id);
                }
                SwarmEvent::Behaviour(rr::Event::OutboundFailure { peer, .. }) => { busy.remove(&peer); }
                SwarmEvent::Behaviour(rr::Event::Message { peer, message, .. }) => match message {
                    rr::Message::Request { request, channel, .. } => {
                        let remote = request.port;
                        let list = ports.values().copied().take(8).collect();
                        let answer = node.answer(request, list).map_err(debug)?;
                        if answer.is_some() && (39000..39032).contains(&remote) && remote != own {
                            ports.insert(peer, remote);
                        }
                        let _ = swarm.behaviour_mut().send_response(channel, answer);
                    }
                    rr::Message::Response { response, .. } => {
                        busy.remove(&peer);
                        let Some(data) = response else { continue; };
                        if !node.receive(&data, peer).map_err(debug)? { continue; }
                        if !data.blocks.is_empty() {
                            known.insert(peer, (node.store.chain().checkpoint().tip, data.tip));
                        }
                        // Only discover other sandbox ports, never arbitrary remote addresses.
                        for p in data.ports {
                            if (39000..39032).contains(&p) && p != own && !ports.values().any(|port| *port == p) && swarm.connected_peers().count() < 8 {
                                let _ = swarm.dial(local(p));
                                break;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}
