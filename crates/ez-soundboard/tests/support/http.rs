//! A one-request HTTP server in the test process, standing in for VB-Audio's download site
//! (#75): plain HTTP on 127.0.0.1, std only.

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::mpsc;

/// A server answering one request; its address is `url`.
pub struct Server {
    pub url: String,
    release: Option<mpsc::Sender<()>>,
}

impl Server {
    /// Answers the request with `status` and `body` (with its Content-Length).
    pub fn new(status: u16, body: &[u8]) -> Server {
        Server::start(status, body.to_vec(), false)
    }

    /// Sends the headers and the first half of `body`, then waits for [`Server::release`]
    /// before the rest, so the download can be seen in progress.
    pub fn holding(body: &[u8]) -> Server {
        Server::start(200, body.to_vec(), true)
    }

    /// Sends the rest of a held body.
    pub fn release(&mut self) {
        if let Some(go) = self.release.take() {
            let _ = go.send(());
        }
    }

    fn start(status: u16, body: Vec<u8>, hold: bool) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!(
            "http://{}/Download_CABLE/pack.zip",
            listener.local_addr().unwrap()
        );
        let (go, wait) = mpsc::channel::<()>();
        std::thread::spawn(move || {
            let Ok((stream, _)) = listener.accept() else {
                return;
            };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            while reader.read_line(&mut line).is_ok_and(|n| n > 0) && line != "\r\n" {
                line.clear();
            }
            let mut stream = stream;
            let head = format!(
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let half = if hold { body.len() / 2 } else { body.len() };
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body[..half]);
            let _ = stream.flush();
            if hold {
                let _ = wait.recv();
            }
            let _ = stream.write_all(&body[half..]);
        });
        Server {
            url,
            release: hold.then_some(go),
        }
    }
}

/// A URL on a port nothing listens on: no connection.
pub fn closed_url() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    format!("http://{addr}/Download_CABLE/pack.zip")
}

/// The SHA256 of `bytes` in hex, as a pinned hash is written.
pub fn sha256(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
