#![forbid(unsafe_code)]
//! Opt-in local v2 laboratory. No public listeners or arbitrary destination addresses.

mod state;

use libp2p::futures::StreamExt;
use libp2p::request_response::{self as rr, ProtocolSupport};
use libp2p::swarm::SwarmEvent;
use libp2p::{noise, tcp, yamux, Multiaddr, StreamProtocol, SwarmBuilder};
use lolcoin_storage::lab::Node;
use lolcoin_storage::Error;
use state::{Download, Page, Poll};
use std::collections::HashMap;
use std::io::BufRead;
use std::path::Path;
use std::time::Duration;

fn port(s: &str) -> Result<u16, String> {
    s.parse()
        .ok()
        .filter(|n| (39000..39032).contains(n))
        .ok_or_else(|| "expected port 39000..39031".into())
}

fn local(n: u16) -> Multiaddr {
    format!("/ip4/127.0.0.1/tcp/{n}").parse().expect("loopback")
}

fn debug(e: impl std::fmt::Debug) -> String {
    format!("{e:?}")
}

#[tokio::main]
async fn main() -> Result<(), String> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if !(4..=5).contains(&args.len()) || args[0] != "--local-demo" {
        return Err("usage: lolcoin-node --local-demo DIR PORT START_UNIX [SEED_PORT]".into());
    }
    let own = port(&args[2])?;
    let start = args[3].parse::<u64>().map_err(debug)?;
    let seed = args.get(4).map(|s| port(s)).transpose()?;
    let mut node = Node::launch(Path::new(&args[1]), own, start)?;
    let protocol = StreamProtocol::new("/lolcoin/local/v2/draft1/2");
    let config = rr::Config::default()
        .with_request_timeout(Duration::from_secs(8))
        .with_max_concurrent_streams(8);
    let behaviour = rr::cbor::Behaviour::<Poll, Option<Page>>::new(
        [(protocol, ProtocolSupport::Full)],
        config,
    );
    let mut swarm = SwarmBuilder::with_new_identity()
        .with_tokio()
        .with_tcp(
            tcp::Config::default(),
            noise::Config::new,
            yamux::Config::default,
        )
        .map_err(debug)?
        .with_behaviour(|_| behaviour)
        .map_err(debug)?
        .with_swarm_config(|cfg| cfg.with_idle_connection_timeout(Duration::from_secs(30)))
        .build();
    swarm.listen_on(local(own)).map_err(debug)?;
    let mut ports = HashMap::new();
    let mut downloads = HashMap::<_, Download>::new();
    let mut busy = HashMap::new();
    let mut tick = tokio::time::interval(Duration::from_millis(800));
    let (input, mut commands) = tokio::sync::mpsc::channel(8);
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if input.blocking_send(line).is_err() {
                break;
            }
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
                for peer in peers {
                    busy.entry(peer).or_insert_with(|| {
                        let poll = downloads.entry(peer).or_default().poll(&node);
                        swarm.behaviour_mut().send_request(&peer, poll)
                    });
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
                    downloads.remove(&peer_id);
                    busy.remove(&peer_id);
                }
                SwarmEvent::Behaviour(rr::Event::OutboundFailure { peer, request_id, .. }) => {
                    if busy.get(&peer) == Some(&request_id) {
                        busy.remove(&peer);
                        downloads.remove(&peer);
                    }
                }
                SwarmEvent::Behaviour(rr::Event::Message { peer, message, .. }) => match message {
                    rr::Message::Request { request, channel, .. } => {
                        let remote = request.port;
                        let list = ports.values().copied().take(8).collect();
                        let answer = request.answer(&node, list).map_err(debug)?;
                        if answer.is_some() && (39000..39032).contains(&remote) && remote != own {
                            ports.insert(peer, remote);
                        }
                        let _ = swarm.behaviour_mut().send_response(channel, answer);
                    }
                    rr::Message::Response { request_id, response } => {
                        if busy.get(&peer) != Some(&request_id) { continue; }
                        busy.remove(&peer);
                        let Some(data) = response else {
                            downloads.remove(&peer);
                            continue;
                        };
                        let Some(download) = downloads.get_mut(&peer) else { continue; };
                        if !download.accept(&mut node, &data).map_err(debug)? {
                            downloads.remove(&peer);
                            continue;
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
