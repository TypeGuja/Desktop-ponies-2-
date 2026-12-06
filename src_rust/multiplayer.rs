//! Direct two-player connection. The host's computer accepts one peer; no
//! central game server is involved. Only pony state is sent, never the desktop.

use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SharedPony {
    pub directory: String,
    pub behavior: String,
    pub x: f32,
    pub y: f32,
    pub facing_right: bool,
    pub time_ms: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Message {
    Snapshot {
        ponies: Vec<SharedPony>,
    },
    WindowFrame {
        enabled: bool,
        title: String,
        jpeg_base64: String,
    },
}

pub fn host<A: ToSocketAddrs + Send + 'static>(addr: A, events: Sender<Result<TcpStream, String>>) {
    thread::spawn(move || {
        let result = TcpListener::bind(addr)
            .and_then(|listener| listener.accept().map(|(stream, _)| stream));
        let _ = events.send(result.map_err(|e| e.to_string()));
    });
}

pub fn join<A: ToSocketAddrs + Send + 'static>(addr: A, events: Sender<Result<TcpStream, String>>) {
    thread::spawn(move || {
        let result = (|| -> Result<TcpStream, String> {
            addr.to_socket_addrs()
                .map_err(|e| e.to_string())?
                .find_map(|address| {
                    TcpStream::connect_timeout(&address, Duration::from_secs(8)).ok()
                })
                .ok_or_else(|| {
                    "Не удалось подключиться. Проверьте адрес, доступность порта и настройки сети."
                        .to_string()
                })
        })();
        let _ = events.send(result);
    });
}

pub fn read_loop(stream: TcpStream, messages: Sender<Message>) {
    thread::spawn(move || {
        let mut reader = BufReader::new(stream);
        let mut line = Vec::new();
        loop {
            line.clear();
            let mut complete = false;
            while !complete {
                let available = match reader.fill_buf() {
                    Ok([]) | Err(_) => return,
                    Ok(bytes) => bytes,
                };
                let take = available.iter().position(|b| *b == b'\n').map_or(available.len(), |i| i + 1);
                if line.len() + take > 1_000_000 { return; }
                complete = available.get(take.wrapping_sub(1)) == Some(&b'\n');
                line.extend_from_slice(&available[..take]);
                reader.consume(take);
            }
            if let Ok(message) = serde_json::from_slice::<Message>(&line) {
                let _ = messages.send(message);
                }
        }
    });
}

pub fn send(stream: &mut TcpStream, message: &Message) -> std::io::Result<()> {
    serde_json::to_writer(&mut *stream, message)?;
    stream.write_all(b"\n")?;
    stream.flush()
}
