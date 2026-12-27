//! A file from a public server, such as an on-device model. No key goes with it, and where a server
//! points to is left to the caller, who knows which servers are allowed.

use std::io::Read;
use std::time::Duration;

use super::http::agent;

/// The longest silence of a server.
const IDLE: Duration = Duration::from_secs(20);

/// What a server answered.
pub enum File {
    /// The file from byte `from` on.
    Body {
        from: u64,
        reader: Box<dyn Read + Send>,
    },
    /// It is at this address.
    Moved(String),
}

/// Asks for the file at `address`, from byte `from` on. Only `https`.
///
/// # Errors
/// What went wrong, in fixed words.
pub fn fetch_file(address: &str, from: u64) -> Result<File, &'static str> {
    fetch(address, from, true)
}

/// `encrypted: false` allows plain `http`, for a server on this computer.
pub(crate) fn fetch(address: &str, from: u64, encrypted: bool) -> Result<File, &'static str> {
    let mut request = agent(encrypted, IDLE).get(address);
    if from > 0 {
        request = request.header("range", format!("bytes={from}-"));
    }
    let response = request
        .call()
        .map_err(|_| "the server could not be reached")?;
    let header = |name: &str| response.headers().get(name)?.to_str().ok();
    let from = match response.status().as_u16() {
        200 => 0,
        206 => header("content-range")
            .and_then(begins)
            .ok_or("the server did not say which part of the file it sends")?,
        301 | 302 | 303 | 307 | 308 => {
            let to = header("location").and_then(|to| resolve(address, to));
            return Ok(File::Moved(
                to.ok_or("the server points to an address that is none")?,
            ));
        }
        404 | 410 => return Err("the server does not have this file any more"),
        408 | 429 | 500..=599 => return Err("the server is busy"),
        _ => return Err("the server does not hand out this file"),
    };
    let reader = Box::new(response.into_body().into_reader());
    Ok(File::Body { from, reader })
}

/// 5 of `bytes 5-9/10`.
fn begins(range: &str) -> Option<u64> {
    let (from, _) = range.trim().strip_prefix("bytes ")?.split_once('-')?;
    from.parse().ok()
}

/// Servers may leave out the part that stays the same.
fn resolve(address: &str, to: &str) -> Option<String> {
    let (scheme, rest) = address.split_once("://")?;
    let host = rest.split('/').next()?;
    match to {
        _ if to.contains("://") => Some(to.to_owned()),
        _ if to.starts_with("//") => Some(format!("{scheme}:{to}")),
        _ if to.starts_with('/') => Some(format!("{scheme}://{host}{to}")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{Script, Server};
    use super::*;

    fn body(file: Result<File, &'static str>) -> (u64, String) {
        match file {
            Ok(File::Body { from, mut reader }) => {
                let mut text = String::new();
                reader.read_to_string(&mut text).unwrap();
                (from, text)
            }
            Ok(File::Moved(to)) => panic!("it points to {to}"),
            Err(error) => panic!("{error}"),
        }
    }

    #[test]
    fn a_file_is_fetched_whole_or_from_where_it_stopped() {
        let server = Server::start(vec![
            Script::json(200, "0123456789"),
            Script::json(206, "56789").header("content-range: bytes 5-9/10"),
            Script::json(200, "0123456789"),
        ]);
        let address = server.endpoint().url("/m.bin?x=1");
        let get = |from| body(fetch(&address, from, false));
        assert_eq!(get(0), (0, "0123456789".to_owned()));
        assert_eq!(get(5), (5, "56789".to_owned()));
        // A server may ignore the range.
        assert_eq!(get(5), (0, "0123456789".to_owned()));
        let asked = server.requests();
        assert_eq!(asked[0].header("range"), None);
        assert_eq!(asked[1].header("range"), Some("bytes=5-"));
        assert!(asked[1].head.starts_with("GET /v1/m.bin?x=1 "));
        for secret in ["authorization", "cookie", "referer"] {
            assert_eq!(asked[1].header(secret), None);
        }
    }

    #[test]
    fn a_server_that_points_elsewhere_is_not_followed() {
        let to = |to: &str| Script::json(302, "").header(&format!("location: {to}"));
        let server = Server::start(vec![
            to("https://cdn.example/a?sig=1"),
            to("/b"),
            to("//cdn.example/c"),
            to("d"),
            Script::json(302, ""),
        ]);
        let address = server.endpoint().url("/m.bin");
        let host = address.strip_suffix("/v1/m.bin").unwrap().to_owned();
        let get = || match fetch(&address, 0, false) {
            Ok(File::Moved(to)) => Some(to),
            _ => None,
        };
        assert_eq!(get().unwrap(), "https://cdn.example/a?sig=1");
        assert_eq!(get().unwrap(), format!("{host}/b"));
        assert_eq!(get().unwrap(), "http://cdn.example/c");
        assert_eq!((get(), get()), (None, None));
        assert_eq!(server.requests().len(), 5);
    }

    #[test]
    fn errors_are_told_in_our_words_and_nothing_goes_out_unencrypted() {
        let server = Server::start(vec![
            Script::json(404, "SECRET"),
            Script::json(503, "SECRET"),
            Script::json(403, "SECRET"),
            Script::json(206, "x"),
        ]);
        let address = server.endpoint().url("/m.bin");
        for _ in 0..4 {
            let error = fetch(&address, 0, false).err().unwrap();
            assert!(error.starts_with("the server") && !error.contains("SECRET"));
        }
        assert!(fetch_file(&address, 0).is_err());
        assert_eq!(server.requests().len(), 4);
    }
}
