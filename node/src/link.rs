//! Operator-selected private IPv4 lab, with no DNS, wildcard bind or discovery.
use crate::{local, port, Multiaddr};
use std::net::{Ipv4Addr, SocketAddrV4};

#[derive(Clone, Copy)]
pub struct Link(Option<Ipv4Addr>);

fn private(ip: Ipv4Addr) -> bool {
    ip.is_private() && !matches!(ip.octets()[3], 0 | 255)
}

impl Link {
    pub fn parse(args: &[String]) -> Result<Self, String> {
        match args {
            [] => Ok(Self(None)),
            [flag, host] if flag == "--lan" => {
                let ip = host.parse().map_err(|_| "expected IPv4")?;
                if private(ip) {
                    return Ok(Self(Some(ip)));
                }
                Err("expected a private IPv4 host".into())
            }
            _ => Err("expected --lan PRIVATE_IPV4".into()),
        }
    }

    pub fn listen(self, n: u16) -> Multiaddr {
        match self.0 {
            None => local(n),
            Some(ip) => destination(SocketAddrV4::new(ip, n)),
        }
    }

    pub fn target(self, text: &str) -> Result<SocketAddrV4, String> {
        let Some(own) = self.0 else {
            return Ok(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port(text)?));
        };
        let peer: SocketAddrV4 = text.parse().map_err(|_| "expected IP:PORT")?;
        let ip = *peer.ip();
        if !private(ip) || own == ip || own.octets()[..3] != ip.octets()[..3] {
            return Err("expected another host in the same private /24".into());
        }
        port(&peer.port().to_string())?;
        Ok(peer)
    }
}

pub fn destination(addr: SocketAddrV4) -> Multiaddr {
    format!("/ip4/{}/tcp/{}", addr.ip(), addr.port())
        .parse()
        .expect("typed IPv4 endpoint")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_private_segment_only() {
        let lan = |host: &str| Link::parse(&["--lan".into(), host.into()]);
        let invalid = ["0.0.0.0", "127.0.0.1", "192.0.2.1", "10.0.0.255", "host"];
        for host in invalid {
            assert!(lan(host).is_err());
        }
        let link = lan("10.0.0.1").unwrap();
        for target in [
            "10.0.0.1:39001",
            "10.0.1.2:39001",
            "10.0.0.2:80",
            "39001",
            "example.org:39001",
        ] {
            assert!(link.target(target).is_err());
        }
        assert!(link.target("10.0.0.2:39001").is_ok());
        assert!(Link::parse(&[]).unwrap().target("10.0.0.2:39001").is_err());
    }
}
