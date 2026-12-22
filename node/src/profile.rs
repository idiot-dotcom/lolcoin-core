//! Persistent transport identity and operator-provided dial targets.
//! The node already holds the exclusive RocksDB lock on this directory.
use crate::{debug, link::Link, PeerId, PEERS};
use libp2p::identity::Keypair;
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::net::SocketAddrV4;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};

fn create(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(debug)?;
    file.write_all(bytes).map_err(debug)?;
    file.sync_all().map_err(debug)
}

fn check(path: &Path, directory: bool) -> Result<(), String> {
    let meta = path.symlink_metadata().map_err(debug)?;
    if (directory && !meta.is_dir()) || (!directory && !meta.is_file()) {
        return Err("unexpected transport profile entry".into());
    }
    #[cfg(unix)]
    if meta.mode() & 0o077 != 0 {
        return Err("transport profile must be private".into());
    }
    Ok(())
}

fn read(path: &Path) -> Result<Zeroizing<Vec<u8>>, String> {
    check(path, false)?;
    let mut bytes = Zeroizing::new(Vec::with_capacity(1025));
    File::open(path)
        .map_err(debug)?
        .take(1025)
        .read_to_end(&mut bytes)
        .map_err(debug)?;
    if bytes.len() > 1024 {
        return Err("oversized transport file".into());
    }
    Ok(bytes)
}

pub struct Profile {
    dir: PathBuf,
    id: PeerId,
    pub targets: BTreeMap<PeerId, SocketAddrV4>,
}

impl Profile {
    pub fn open(root: &Path, own: u16, link: Link) -> Result<(Keypair, Self), String> {
        let dir = root.join("local-transport");
        let key = dir.join("identity.pb");
        let book = dir.join("peers");
        if !dir.try_exists().map_err(debug)? {
            let builder = &mut fs::DirBuilder::new();
            #[cfg(unix)]
            builder.mode(0o700);
            builder.create(&dir).map_err(debug)?;
            let pair = Keypair::generate_ed25519();
            let bytes = Zeroizing::new(pair.to_protobuf_encoding().map_err(debug)?);
            create(&key, &bytes)?;
            create(
                &book,
                format!("{}\n", pair.public().to_peer_id()).as_bytes(),
            )?;
        }
        check(&dir, true)?;
        if dir.join("peers.new").try_exists().map_err(debug)? {
            return Err("unfinished peer update, inspect local-transport before restart".into());
        }
        let pair =
            Keypair::from_protobuf_encoding(&read(&key)?).map_err(|_| "invalid transport key")?;
        let id = pair.public().to_peer_id();
        let data = read(&book)?;
        let mut lines = std::str::from_utf8(&data).map_err(debug)?.lines();
        if lines.next() != Some(id.to_string().as_str()) {
            return Err("peer book belongs to another identity".into());
        }
        let mut targets = BTreeMap::<PeerId, SocketAddrV4>::new();
        for line in lines {
            let (address, remote) = line.split_once(' ').ok_or("invalid peer entry")?;
            let n = link.target(address)?;
            let peer = remote.parse::<PeerId>().map_err(debug)?;
            if peer == id
                || n.port() == own
                || targets.len() >= PEERS
                || targets.values().any(|p| p.port() == n.port())
                || targets.insert(peer, n).is_some()
            {
                return Err("invalid peer book".into());
            }
        }
        Ok((pair, Self { dir, id, targets }))
    }

    pub fn set(&mut self, peer: PeerId, target: Option<SocketAddrV4>) -> Result<(), String> {
        let mut next = self.targets.clone();
        next.remove(&peer);
        if let Some(n) = target {
            if next.len() >= PEERS || next.values().any(|p| p.port() == n.port()) {
                return Err("peer book full or port already pinned".into());
            }
            next.insert(peer, n);
        }
        if next == self.targets {
            return Ok(());
        }
        let mut text = format!("{}\n", self.id);
        for (id, n) in &next {
            let address = if n.ip().is_loopback() {
                n.port().to_string()
            } else {
                n.to_string()
            };
            text.push_str(&format!("{address} {id}\n"));
        }
        let tmp = self.dir.join("peers.new");
        create(&tmp, text.as_bytes())?;
        fs::rename(tmp, self.dir.join("peers")).map_err(debug)?;
        #[cfg(unix)]
        File::open(&self.dir)
            .and_then(|f| f.sync_all())
            .map_err(debug)?;
        self.targets = next;
        Ok(())
    }
}
