use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::fs;
use std::{
    env,
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpStream},
    time::Duration,
};

const PEER_ID: &str = "00112233445566778899";

#[derive(Deserialize)]
struct Torrent {
    announce: String,
    info: Info,
}
#[allow(dead_code)]
#[derive(Deserialize, Serialize)]
struct Info {
    name: String,
    length: usize,
    #[serde(rename = "piece length")]
    piece_length: usize,
    #[serde(with = "serde_bytes")]
    pieces: Vec<u8>,
}

#[derive(Deserialize, Serialize)]
struct TrackerResponse {
    interval: usize,
    #[serde(with = "serde_bytes")]
    peers: Vec<u8>,
}

//private helper struct, used to get the raw info so I have consistent hashes for info in a Torrent
#[derive(Deserialize)]
struct RawTorrent {
    info: serde_bencode::value::Value,
}

fn parse_torrent(arg: Vec<String>) -> anyhow::Result<(Torrent, Vec<u8>)> {
    let contents = fs::read(&arg[2])?;
    let deserialized: Torrent = serde_bencode::from_bytes(&contents)?;

    let raw: RawTorrent = serde_bencode::from_bytes(&contents)?;
    let info_bytes = serde_bencode::to_bytes(&raw.info)?; // we take the entire info dict not just a part of it in case a server has more value in the info dict like private or source

    let hash = Sha1::digest(&info_bytes);

    Ok((deserialized, hash.to_vec()))
}

fn peer_connect(addr: SocketAddr, info_hash_bytes: &[u8]) -> anyhow::Result<(TcpStream, [u8; 20])> {
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3))?;
    let mut handshake = Vec::new();
    handshake.push(19u8);
    handshake.extend_from_slice(b"BitTorrent protocol");
    handshake.extend_from_slice(&[0u8; 8]);
    handshake.extend_from_slice(info_hash_bytes);
    handshake.extend_from_slice(PEER_ID.as_bytes());

    stream.write_all(&handshake)?;

    let mut buf = [0u8; 68];

    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream
        .read_exact(&mut buf)
        .with_context(|| format!("{}: no handshake reply", addr))?;

    let pstrlen = buf[0]; // offset byte, should be 19.
    let pstr = &buf[1..20]; //  "BitTorrent protocol" banner       
    let reply_info_hash = &buf[28..48];
    let reply_peer_id = &buf[48..68]; // peer's own id 

    if pstrlen != 19 {
        bail!("bad protocol string length");
    }

    if pstr != b"BitTorrent protocol" {
        bail!("bad protocol string");
    }

    if reply_info_hash != info_hash_bytes {
        // same info_hash should be echoed back.
        bail!("info_hash mismatch");
    }
    if reply_peer_id == PEER_ID.as_bytes() {
        bail!("peer is ourselves");
    }

    let peer_id: [u8; 20] = reply_peer_id.try_into()?;

    Ok((stream, peer_id))
}

fn read_message(stream: &mut TcpStream) -> anyhow::Result<(u8, Vec<u8>)> {
    let mut length_bytes = [0u8; 4];
    stream.read_exact(&mut length_bytes)?;

    let length = u32::from_be_bytes(length_bytes);

    if length == 0 {
        bail!("no id, no payload");
    }
    if length > 17_000 {
        bail!("message too big: {} bytes", length);
    }

    let mut body = vec![0u8; length as usize];
    stream.read_exact(&mut body)?;

    let id = body[0];
    let payload = body[1..].to_vec();

    Ok((id, payload))
}

fn send_message(stream: &mut TcpStream, id: u8, payload: &[u8]) -> anyhow::Result<()> {
    let length = 1 + payload.len() as u32;

    let mut message = Vec::new();
    message.extend_from_slice(&length.to_be_bytes());
    message.push(id);
    message.extend_from_slice(payload);

    stream.write_all(&message)?;
    Ok(())
}

fn wait_for_unchoke(stream: &mut TcpStream) -> anyhow::Result<()> {
    send_message(stream, 2, &[])?;

    loop {
        let (id, payload) = read_message(stream)?;

        match id {
            1 => return Ok(()),
            _ => println!("skipping id {}: {:?}", id, payload),
        }
    }
}

fn download_piece(stream: &mut TcpStream, info: &Info, index: usize) -> anyhow::Result<Vec<u8>> {
    let start = index * info.piece_length;
    let size = info.piece_length.min(info.length - start);

    let mut piece = Vec::new();
    let mut begin = 0;

    while begin < size {
        let block = (size - begin).min(16_384);

        let mut request = Vec::new();
        request.extend_from_slice(&(index as u32).to_be_bytes());
        request.extend_from_slice(&(begin as u32).to_be_bytes());
        request.extend_from_slice(&(block as u32).to_be_bytes());

        send_message(stream, 6, &request)?;

        let (id, payload) = read_message(stream)?;

        if id != 7 || payload.len() != 8 + block {
            bail!("Bad block at: {}", begin);
        }

        piece.extend_from_slice(&payload[8..]);
        begin += block;
    }

    let hash = Sha1::digest(&piece);
    let expected = &info.pieces[index * 20..index * 20 + 20];

    if hash.as_slice() != expected {
        bail!("piece {} failed its hash check", index);
    }

    Ok(piece)
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = env::args().collect();
    let command = &args[1];
    eprintln!("Logs from the program will appear here!");

    match command.as_str() {
        "decode" => {
            let encoded_value = &args[2];
            let decoded_value: serde_bencode::value::Value =
                serde_bencode::from_str(encoded_value)?;
            println!("{:?}", decoded_value);
        }
        "info" => {
            let (deserialized, info_hash_bytes) = parse_torrent(args)?;
            println!("Here is Tracker URL: {}", deserialized.announce);
            println!("Here is the length: {}", deserialized.info.length);
            println!("Here is the info hash: {}", hex::encode(info_hash_bytes));
        }
        "peers" => {
            let (deserialized, info_hash_bytes) = parse_torrent(args)?;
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

            let res = reqwest::blocking::get(&req)
                .with_context(|| format!("Error trying to connect to tracker: {}", deserialized.announce))?;

            let body = res.bytes()?;
            let deserialized_res: TrackerResponse = serde_bencode::from_bytes(&body)?;

            let mut valid_peers: Vec<SocketAddr> = Vec::new();

            for address in deserialized_res.peers.chunks_exact(6) {
                let ip = Ipv4Addr::new(address[0], address[1], address[2], address[3]);
                let port = u16::from_be_bytes([address[4], address[5]]);
                let addr = SocketAddr::V4(SocketAddrV4::new(ip, port));

                match peer_connect(addr, &info_hash_bytes) {
                    Ok((mut stream, peer_id)) => {
                        println!("Successfully connected to: {} peer id: {}", addr, hex::encode(peer_id));
                        wait_for_unchoke(&mut stream)?;

                        let mut contents: Vec<u8> = Vec::new();
                        let mut index = 0;

                        while contents.len() < deserialized.info.length {
                            let piece = download_piece(&mut stream, &deserialized.info, index)?;

                            contents.extend_from_slice(&piece);
                            println!("Piece # {}; Download: {}/{}", index, contents.len(), deserialized.info.length);

                            index += 1;

                        }
                        fs::write("/tmp/sample.txt", &contents)?; 
                        valid_peers.push(addr);
                        break;
                    }
                    Err(e) => {
                        eprintln!("Error: {} Failed to connect to peer: {:#}", addr, e);
                    }
                }
            }
        }
        _ => println!("unknown command: {}", args[1]),
    }

    Ok(())
}
