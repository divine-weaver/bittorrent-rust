use crate::PEER_ID;
use crate::torrent::Info;
use anyhow::{Context, bail};
use sha1::{Digest, Sha1};
use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream},
    time::Duration,
};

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
pub fn download_file(
    peers: &[SocketAddr],
    info: &Info,
    info_hash_bytes: &[u8],
) -> anyhow::Result<Vec<u8>> {
    for addr in peers {
        match peer_connect(*addr, info_hash_bytes) {
            Ok((mut stream, peer_id)) => {
                println!(
                    "Successfully connected to: {} peer id: {}",
                    addr,
                    hex::encode(peer_id)
                );
                wait_for_unchoke(&mut stream)?;

                let mut contents: Vec<u8> = Vec::new();
                let mut index = 0;

                while contents.len() < info.length {
                    let piece = download_piece(&mut stream, info, index)?;
                    contents.extend_from_slice(&piece);
                    println!(
                        "Piece # {}; Download: {}/{}",
                        index,
                        contents.len(),
                        info.length
                    );
                    index += 1;
                }

                return Ok(contents);
            }
            Err(e) => {
                eprintln!("Error: {} Failed to connect to peer: {:#}", addr, e);
            }
        }
    }

    bail!("no peer could give us the file");
}
