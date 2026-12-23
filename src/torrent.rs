use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::fs;

#[derive(Deserialize)]
pub struct Torrent {
    pub announce: String,
    pub info: Info,
}
#[allow(dead_code)]
#[derive(Deserialize, Serialize)]
pub struct Info {
    pub name: String,
    pub length: usize,
    #[serde(rename = "piece length")]
    pub piece_length: usize,
    #[serde(with = "serde_bytes")]
    pub pieces: Vec<u8>,
}

//private helper struct, used to get the raw info so I have consistent hashes for info in a Torrent
#[derive(Deserialize)]
struct RawTorrent {
    info: serde_bencode::value::Value,
}

pub fn parse_torrent(arg: Vec<String>) -> anyhow::Result<(Torrent, Vec<u8>)> {
    let contents = fs::read(&arg[2])?;
    let deserialized: Torrent = serde_bencode::from_bytes(&contents)?;

    let raw: RawTorrent = serde_bencode::from_bytes(&contents)?;
    let info_bytes = serde_bencode::to_bytes(&raw.info)?; // we take the entire info dict not just a part of it in case a server has more value in the info dict like private or source

    let hash = Sha1::digest(&info_bytes);

    Ok((deserialized, hash.to_vec()))
}
