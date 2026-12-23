mod peer;
mod torrent;
mod tracker;

use peer::download_file;
use torrent::parse_torrent;
use tracker::get_peers;

use std::{env, fs};

const PEER_ID: &str = "00112233445566778899";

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
        "peers" => {
            let (deserialized, info_hash_bytes) = parse_torrent(args)?;
            let peers = get_peers(&deserialized, &info_hash_bytes)?;
            let contents = download_file(&peers, &deserialized.info, &info_hash_bytes)?;
            fs::write("/tmp/sample.txt", &contents)?;
        }
        _ => println!("unknown command: {}", args[1]),
    }

    Ok(())
}
