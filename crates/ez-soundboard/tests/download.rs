//! The download of VB-CABLE's pack (#75) against a local server in this process: the bytes
//! and their progress, an HTTP error, and no connection.

#[path = "support/http.rs"]
mod http;

use ez_soundboard::download::fetch;
use http::{closed_url, Server};

#[test]
fn downloads_the_whole_file_and_tells_how_far_it_is() {
    let body: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
    let server = Server::new(200, &body);
    let mut seen = Vec::new();
    let got = fetch(&server.url, |got, total| seen.push((got, total))).unwrap();
    assert_eq!(got, body);
    assert_eq!(seen.first(), Some(&(0, Some(100_000))));
    assert_eq!(seen.last(), Some(&(100_000, Some(100_000))));
    assert!(seen.windows(2).all(|w| w[0].0 <= w[1].0));
}

#[test]
fn an_http_error_is_a_failure() {
    let server = Server::new(404, b"not here");
    assert!(fetch(&server.url, |_, _| ()).is_err());
}

#[test]
fn no_connection_is_a_failure() {
    assert!(fetch(&closed_url(), |_, _| ()).is_err());
}
