#![forbid(unsafe_code)]
//! Loopback lab and explicitly paired private Devnet v2.

mod explorer;
mod limits;
mod link;
mod profile;
mod state;
mod vault;

use libp2p::allow_block_list::{AllowedPeers, Behaviour};
use libp2p::futures::StreamExt;
use libp2p::request_response::{self as rr, ProtocolSupport};
use libp2p::swarm::dial_opts::DialOpts;
use libp2p::swarm::{behaviour::toggle::Toggle, NetworkBehaviour, SwarmEvent};
use libp2p::{noise, tcp, yamux, Multiaddr, PeerId, StreamProtocol, SwarmBuilder};
use limits::{Budget, PEERS};
use lolcoin_storage::lab::Node;
use lolcoin_storage::Error;
use state::{Download, ForkIndex, Page, Poll};
use std::collections::HashMap;
use std::io::BufRead;
use std::path::Path;
use std::time::{Duration, Instant};

// Keep the admission behaviour generic: its dummy handler has no events.
// The derive can then dispatch both handler types without unreachable calls.
#[derive(NetworkBehaviour)]
struct Network<L, A> {
    limits: L,
    access: A,
    sync: rr::cbor::Behaviour<Poll, Option<Page>>,
}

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
    let mut args: Vec<_> = std::env::args().skip(1).collect();
    let pipe = args.first().is_some_and(|s| s == "--password-stdin");
    if pipe {
        args.remove(0);
    }
    if args.first().is_some_and(|s| s.starts_with("--wallet-")) {
        return vault::command(&args, pipe);
    }
    let closed = args.first().is_some_and(|s| s == "--devnet-v2");
    let spending = closed && args.get(5).is_some_and(|s| s == "--wallet");
    let end = if spending { 8 } else { 5 };
    if closed && args.len() != end && args.len() != end + 2 {
        return Err("--devnet-v2 DIR PORT START ADDRESS [--wallet FILE INDEX] [--lan IP]".into());
    }
    if pipe && !spending {
        return Err("password pipe requires a wallet".into());
    }
    if !closed && (!(4..=5).contains(&args.len()) || args[0] != "--local-demo") {
        return Err("--local-demo DIR PORT START_UNIX [SEED_PORT | --paired | --profile]".into());
    }
    let link = link::Link::parse(args.get(end..).unwrap_or_default())?;
    let own = port(&args[2])?;
    let start = args[3].parse::<u64>().map_err(debug)?;
    let persistent = closed || args.get(4).is_some_and(|s| s == "--profile");
    let paired = persistent || args.get(4).is_some_and(|s| s == "--paired");
    let seed = match args.get(4) {
        Some(s) if !paired => Some(port(s)?),
        _ => None,
    };
    let mut payout = args.get(4).cloned().unwrap_or_default();
    let root = Path::new(&args[1]);
    let mut signer = None;
    let mut node = if closed {
        if spending {
            let unlocked = vault::unlock(&args[6], &args[7], pipe)?;
            let public = unlocked.verifying_key().to_bytes();
            if payout == "auto" {
                payout = lolcoin_address::encode(&public).map_err(String::from)?;
                println!("address {payout}");
            } else if lolcoin_address::decode(&payout)? != public {
                return Err("wallet address mismatch".into());
            }
            signer = Some(unlocked);
        }
        Node::closed(root, own, start, lolcoin_address::decode(&payout)?)?
    } else {
        Node::launch(root, own, start)?
    };
    let mut access = paired.then(Behaviour::<AllowedPeers>::default);
    let (key, mut profile) = if persistent {
        let (key, saved) = profile::Profile::open(root, own, link)?;
        let allowed = access.as_mut().expect("profile requires paired mode");
        for peer in saved.targets.keys() {
            allowed.allow_peer(*peer);
        }
        (key, Some(saved))
    } else {
        (libp2p::identity::Keypair::generate_ed25519(), None)
    };
    let protocol = if closed {
        StreamProtocol::new("/lolcoin/closed/v2/2")
    } else {
        StreamProtocol::new("/lolcoin/local/v2/draft1/3")
    };
    let config = rr::Config::default()
        .with_request_timeout(Duration::from_secs(8))
        .with_max_concurrent_streams(4);
    let codec = rr::cbor::codec::Codec::<Poll, Option<Page>>::default()
        .set_request_size_maximum(limits::REQUEST_BYTES)
        .set_response_size_maximum(limits::RESPONSE_BYTES);
    let protocols = [(protocol, ProtocolSupport::Full)];
    let behaviour = Network {
        limits: limits::connections(),
        access: Toggle::from(access),
        sync: rr::Behaviour::with_codec(codec, protocols, config),
    };
    let mut swarm = SwarmBuilder::with_existing_identity(key)
        .with_tokio()
        .with_tcp(
            tcp::Config::default(),
            noise::Config::new,
            yamux::Config::default,
        )
        .map_err(debug)?
        .with_behaviour(|_| behaviour)
        .map_err(debug)?
        .with_swarm_config(|cfg| {
            cfg.with_idle_connection_timeout(Duration::from_secs(30))
                .with_max_negotiating_inbound_streams(8)
        })
        .build();
    swarm.listen_on(link.listen(own)).map_err(debug)?;
    let mut budget = Budget::default();
    let mut ports = HashMap::new();
    if closed {
        println!("capacity threads={}", lolcoin_storage::lab::worker_limit());
    }
    let mut tracked = None;
    let mut history = lolcoin_storage::lab::History::default();
    let mut forks = ForkIndex::restore(root, &node);
    let mut downloads = HashMap::<_, Download>::new();
    let mut busy = HashMap::new();
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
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
                    ["block", height] => explorer::show(&node, height, "0"),
                    ["block", height, offset] => explorer::show(&node, height, offset),
                    ["forks"] => forks.report(&node),
                    ["lock"] if closed => {
                        signer = None;
                        println!("wallet locked");
                    }
                    ["balance"] | ["balance", _] if closed => {
                        let address = words.get(1).copied().unwrap_or(&payout);
                        let value = lolcoin_address::decode(address).map_err(String::from)
                            .and_then(|key| node.balance(key));
                        match value {
                            Ok(b) => println!("balance available={} immature={} reserved={} pending={} unit=atoms",
                                b.available, b.immature, b.reserved, b.pending),
                            Err(e) => println!("wallet-error {e}"),
                        }
                    }
                    ["send", address, amount, fee] if closed => {
                        let result = (|| -> Result<_, String> {
                            let key = signer.as_ref().ok_or("wallet locked")?;
                            let to = lolcoin_address::decode(address)?;
                            let amount = amount.parse().map_err(|_| "invalid amount in atoms")?;
                            let fee = fee.parse().map_err(|_| "invalid fee in atoms")?;
                            node.send(key, to, amount, fee)
                        })();
                        match result {
                            Ok(id) => {
                                tracked = Some(id);
                                print!("submitted ");
                                for byte in id { print!("{byte:02x}"); }
                                println!();
                            }
                            Err(e) => println!("wallet-error {e}"),
                        }
                    }
                    ["trust", id] if paired => {
                        let own_id = *swarm.local_peer_id();
                        let access = swarm.behaviour_mut().access.as_mut().expect("paired mode");
                        match id.parse::<PeerId>() {
                            Ok(peer) if peer != own_id && access.allowed_peers().len() < PEERS => {
                                access.allow_peer(peer);
                                println!("trusted {peer}");
                            }
                            _ => println!("trust denied"),
                        }
                    }
                    ["pair", target, id] if closed => {
                        let own_id = *swarm.local_peer_id();
                        let access = swarm.behaviour_mut().access.as_mut().expect("closed");
                        let saved = profile.as_mut().expect("closed");
                        match (link.target(target), id.parse::<PeerId>()) {
                            (Ok(n), Ok(peer)) if peer != own_id && n.port() != own
                                && (access.allowed_peers().contains(&peer) || access.allowed_peers().len() < PEERS)
                                && !saved.targets.iter().any(|(p, addr)| {
                                    (*p == peer && *addr != n) || (*p != peer && addr.port() == n.port())
                                }) => {
                                saved.set(peer, Some(n))?;
                                access.allow_peer(peer);
                                println!("paired {n} {peer}");
                            }
                            _ => println!("pair denied"),
                        }
                    }
                    ["remember", target, id] if persistent => {
                        let allowed = swarm.behaviour().access.as_ref().expect("profile");
                        match (link.target(target), id.parse::<PeerId>()) {
                            (Ok(n), Ok(peer)) if n.port() != own && allowed.allowed_peers().contains(&peer) => {
                                let saved = profile.as_mut().expect("profile");
                                saved.set(peer, Some(n))?;
                                println!("remembered {n} {peer}");
                            }
                            _ => println!("remember denied"),
                        }
                    }
                    ["known"] if persistent => {
                        for (id, n) in &profile.as_ref().expect("profile").targets {
                            println!("known {n} {id}");
                        }
                    }
                    ["revoke", id] if paired => {
                        if let Ok(peer) = id.parse::<PeerId>() {
                            let access = swarm.behaviour_mut().access.as_mut().expect("paired mode");
                            if let Some(saved) = &mut profile {
                                saved.set(peer, None)?;
                            }
                            access.disallow_peer(peer);
                            busy.remove(&peer);
                            downloads.remove(&peer);
                            ports.remove(&peer);
                            let _ = swarm.disconnect_peer_id(peer);
                            println!("revoked {peer}");
                        } else {
                            println!("invalid peer");
                        }
                    }
                    ["connect", target, id] if paired => {
                        let access = swarm.behaviour().access.as_ref().expect("paired mode");
                        match (link.target(target), id.parse::<PeerId>()) {
                            (Ok(n), Ok(peer)) if access.allowed_peers().contains(&peer)
                                && !swarm.is_connected(&peer) && budget.dial(own, n.port(), Instant::now()) => {
                                // Pin the authenticated peer, but never reuse the listener's
                                // TCP tuple across rapid stop/start cycles on Windows.
                                let opts = DialOpts::peer_id(peer)
                                    .addresses(vec![link::destination(n)])
                                    .allocate_new_port()
                                    .build();
                                if let Err(e) = swarm.dial(opts) { println!("dial failed {e}"); }
                            }
                            _ => println!("connection denied or retry delay active"),
                        }
                    }
                    ["history", offset] if closed => {
                        if let Ok(offset) = offset.parse::<usize>() {
                            let key = lolcoin_address::decode(&payout)?;
                            if history.report(&node, key, offset, tracked).is_err() {
                                history = Default::default();
                                println!("history-error unavailable");
                            }
                        } else { println!("history-error offset"); }
                    }
                    ["cpu", count] if closed => {
                        let limit = lolcoin_storage::lab::worker_limit();
                        let Some(n) = count.parse::<usize>().ok().filter(|n| (1..=limit).contains(n)) else {
                            println!("rejected threads limit={limit}");
                            node.status(swarm.connected_peers().count());
                            continue;
                        };
                        match node.desktop_mine(n) {
                            Ok(stats) => {
                                print!("work threads={} hashes={} ns={} difficulty={:.10} target=",
                                    stats.workers, stats.attempts, stats.elapsed.as_nanos(), stats.difficulty());
                                for byte in stats.target { print!("{byte:02x}"); }
                                println!();
                            }
                            Err(Error::Block(e)) => println!("rejected {e:?}"),
                            Err(e) => return Err(debug(e)),
                        }
                    }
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
                    ["pay", _] if closed => println!("demo payments disabled"),
                    ["pay", to] => {
                        if let Err(e) = port(to).and_then(|p| node.pay(p)) { println!("rejected {e}"); }
                    }
                    _ => println!("status | block HEIGHT [OFFSET] | forks | balance [ADDRESS] | send ADDRESS ATOMS FEE | lock | history OFFSET | cpu THREADS | mine N | pay PORT | pair TARGET ID | trust ID | connect PORT ID | remember PORT ID | known | revoke ID | quit"),
                }
                node.status(swarm.connected_peers().count());
            }
            _ = tick.tick() => {
                if let Some(saved) = &profile {
                    for (&peer, &n) in &saved.targets {
                        if !swarm.is_connected(&peer) && budget.dial(own, n.port(), Instant::now()) {
                            let opts = DialOpts::peer_id(peer)
                                .addresses(vec![link::destination(n)])
                                .allocate_new_port()
                                .build();
                            if let Err(e) = swarm.dial(opts) { println!("dial failed {e}"); }
                        }
                    }
                }
                if let Some(n) = seed {
                    if !ports.values().any(|p| *p == n)
                        && swarm.connected_peers().count() < PEERS
                        && budget.dial(own, n, Instant::now())
                    {
                        let _ = swarm.dial(local(n));
                    }
                }
                let peers: Vec<_> = swarm.connected_peers().copied().collect();
                for peer in peers {
                    if let Some(access) = swarm.behaviour().access.as_ref() {
                        if !access.allowed_peers().contains(&peer) { continue; }
                    }
                    if let std::collections::hash_map::Entry::Vacant(slot) = busy.entry(peer) {
                        let download = downloads.entry(peer).or_default();
                        if budget.poll(peer, download.in_progress(&node), Instant::now()) {
                            let poll = download.poll(&node, &mut forks);
                            slot.insert(swarm.behaviour_mut().sync.send_request(&peer, poll));
                        }
                    }
                }
            }
            event = swarm.select_next_some() => match event {
                SwarmEvent::ListenerError { error, .. } => return Err(debug(error)),
                SwarmEvent::ListenerClosed { .. } => return Err("listener closed".into()),
                SwarmEvent::NewListenAddr { address, .. } => println!("ready {address} peer={}", swarm.local_peer_id()),
                SwarmEvent::IncomingConnectionError {
                    error: libp2p::swarm::ListenError::Denied { cause }, ..
                } if paired => println!("inbound-denied {cause}"),
                SwarmEvent::IncomingConnectionError { error, .. } if paired => println!("inbound-error {error}"),
                SwarmEvent::OutgoingConnectionError { error, .. } if paired => println!("outbound-error {error}"),
                SwarmEvent::ConnectionClosed { peer_id, num_established: 0, .. } => {
                    budget.closed(&peer_id);
                    ports.remove(&peer_id);
                    downloads.remove(&peer_id);
                    busy.remove(&peer_id);
                }
                SwarmEvent::Behaviour(NetworkEvent::Sync(rr::Event::OutboundFailure { peer, request_id, .. })) => {
                    if busy.get(&peer) == Some(&request_id) {
                        busy.remove(&peer);
                        downloads.remove(&peer);
                    }
                }
                SwarmEvent::Behaviour(NetworkEvent::Sync(rr::Event::Message { peer, message, .. })) => match message {
                    rr::Message::Request { request, channel, .. } => {
                        if !swarm.is_connected(&peer) { continue; }
                        if let Some(access) = swarm.behaviour().access.as_ref() {
                            if !access.allowed_peers().contains(&peer) { continue; }
                        }
                        if !budget.allow(peer, Instant::now()) {
                            let _ = swarm.behaviour_mut().sync.send_response(channel, None);
                            continue;
                        }
                        if !request.compatible(&node) {
                            println!("isolation peer={peer}");
                            let _ = swarm.disconnect_peer_id(peer);
                            continue;
                        }
                        let remote = request.port;
                        let list = if paired { Vec::new() } else { ports.values().copied().take(PEERS).collect() };
                        let answer = request.answer(&node, list).map_err(debug)?;
                        if answer.is_some() && (39000..39032).contains(&remote) && remote != own {
                            ports.insert(peer, remote);
                        }
                        let _ = swarm.behaviour_mut().sync.send_response(channel, answer);
                    }
                    rr::Message::Response { request_id, response } => {
                        if busy.get(&peer) != Some(&request_id) { continue; }
                        busy.remove(&peer);
                        let Some(data) = response else {
                            downloads.remove(&peer);
                            continue;
                        };
                        let Some(download) = downloads.get_mut(&peer) else { continue; };
                        if !download.accept(&mut node, &data, &mut forks).map_err(debug)? {
                            downloads.remove(&peer);
                            continue;
                        }
                        if paired { continue; }
                        // Only discover other sandbox ports, never arbitrary remote addresses.
                        for p in data.ports {
                            if p < own && !ports.values().any(|port| *port == p)
                                && swarm.connected_peers().count() < PEERS
                                && budget.dial(own, p, Instant::now())
                            {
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
    if let Err(error) = forks.save(root, &node) {
        eprintln!("fork-cache save failed {error}");
    }
    Ok(())
}
