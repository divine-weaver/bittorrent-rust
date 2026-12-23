use crate::PEER_ID;
use crate::torrent::Torrent;
use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};

#[derive(Deserialize, Serialize)]
pub struct TrackerResponse {
    interval: usize,
    #[serde(with = "serde_bytes")]
    peers: Vec<u8>,
}

pub fn get_peers(
    deserialized: &Torrent,
    info_hash_bytes: &[u8],
) -> anyhow::Result<Vec<SocketAddr>> {
    let query = format!(
        "peer_id={}&port=6881&uploaded=0&downloaded=0&left={}&compact=1",
        PEER_ID, deserialized.info.length
    );
    let encoded_hash: String = info_hash_bytes
        .iter()
        .map(|b| format!("%{:02x}", b))
        .collect();
    let req = format!(
        "{}?info_hash={}&{}",
        deserialized.announce, encoded_hash, query
    );

    let res = reqwest::blocking::get(&req).with_context(|| {
        format!(
            "Error trying to connect to tracker: {}",
            deserialized.announce
        )
    })?;

    let body = res.bytes()?;
    let deserialized_res: TrackerResponse = serde_bencode::from_bytes(&body)?;

    let mut peers: Vec<SocketAddr> = Vec::new();

    for address in deserialized_res.peers.chunks_exact(6) {
        let ip = Ipv4Addr::new(address[0], address[1], address[2], address[3]);
        let port = u16::from_be_bytes([address[4], address[5]]);
        let addr = SocketAddr::V4(SocketAddrV4::new(ip, port));
        peers.push(addr);
    }
    Ok(peers)
}
