//! A scripted provider on this computer. No test needs a network or a real key.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::{Answer, ModelEvent, Result};
use super::{Cancel, Capabilities, Endpoint, Provider, Request, Turn};

#[derive(Debug, Clone, Copy, PartialEq)]
enum End {
    Finish,
    /// Keep the connection open and send nothing more.
    Hold,
    /// Close the connection in the middle of the body.
    Break,
}

/// What the server answers to one request.
#[derive(Debug, Clone)]
pub struct Script {
    status: u16,
    headers: Vec<String>,
    chunks: Vec<Vec<u8>>,
    end: End,
    silent: bool,
}

impl Script {
    pub fn json(status: u16, body: &str) -> Script {
        Script {
            status,
            headers: vec!["content-type: application/json".into()],
            chunks: vec![body.as_bytes().to_vec()],
            end: End::Finish,
            silent: false,
        }
    }

    /// A file.
    pub fn bytes(kind: &str, body: &[u8]) -> Script {
        Script {
            headers: vec![format!("content-type: {kind}")],
            chunks: vec![body.to_vec()],
            ..Script::json(200, "")
        }
    }

    /// An event stream; each part is sent, and usually read, on its own.
    pub fn stream(parts: &[&str]) -> Script {
        Script {
            headers: vec!["content-type: text/event-stream".into()],
            chunks: parts.iter().map(|p| p.as_bytes().to_vec()).collect(),
            ..Script::json(200, "")
        }
    }

    /// One `data:` event per JSON text, cut into pieces of `size` bytes, through characters and
    /// events alike.
    pub fn events_in_pieces(events: &[&str], size: usize) -> Script {
        let text: String = events.iter().map(|e| format!("data: {e}\n\n")).collect();
        Script {
            chunks: text.as_bytes().chunks(size).map(<[u8]>::to_vec).collect(),
            ..Script::stream(&[])
        }
    }

    /// Accepts the request and never answers.
    pub fn silent() -> Script {
        Script {
            silent: true,
            end: End::Hold,
            ..Script::json(200, "")
        }
    }

    pub fn header(mut self, line: &str) -> Script {
        self.headers.push(line.to_owned());
        self
    }

    pub fn and_hold(mut self) -> Script {
        self.end = End::Hold;
        self
    }

    pub fn and_break(mut self) -> Script {
        self.end = End::Break;
        self
    }

    fn play(&self, mut stream: &TcpStream) -> std::io::Result<()> {
        if !self.silent {
            write!(stream, "HTTP/1.1 {} X\r\n", self.status)?;
            for line in &self.headers {
                write!(stream, "{line}\r\n")?;
            }
            write!(stream, "transfer-encoding: chunked\r\n\r\n")?;
            for chunk in self.chunks.iter().filter(|c| !c.is_empty()) {
                write!(stream, "{:x}\r\n", chunk.len())?;
                stream.write_all(chunk)?;
                stream.write_all(b"\r\n")?;
                stream.flush()?;
            }
        }
        match self.end {
            End::Finish => write!(stream, "0\r\n\r\n"),
            End::Break => stream.shutdown(std::net::Shutdown::Both),
            End::Hold => {
                stream.set_read_timeout(Some(Duration::from_secs(30)))?;
                let _ = stream.read(&mut [0; 1]);
                Ok(())
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct Received {
    pub head: String,
    pub body: String,
}

impl Received {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.head.lines().skip(1).find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case(name).then(|| value.trim())
        })
    }

    pub fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.body).unwrap()
    }
}

pub struct Server {
    address: String,
    received: Arc<Mutex<Vec<Received>>>,
}

impl Server {
    /// Answers one request per script, in order.
    pub fn start(scripts: Vec<Script>) -> Server {
        Server::start_with(|_| scripts)
    }

    fn serve(listener: TcpListener, address: String, scripts: Vec<Script>) -> Server {
        let received = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&received);
        std::thread::spawn(move || {
            for script in scripts {
                let Ok((stream, _)) = listener.accept() else {
                    return;
                };
                if let Some(request) = receive(&stream) {
                    log.lock().unwrap().push(request);
                    let _ = script.play(&stream);
                }
            }
        });
        Server { address, received }
    }

    pub fn endpoint(&self) -> Endpoint {
        Endpoint::parse(&self.address).unwrap()
    }

    /// Answers that name the server's own address, which nobody knows before it runs.
    pub fn start_with(scripts: impl FnOnce(&str) -> Vec<Script>) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/v1", listener.local_addr().unwrap());
        let scripts = scripts(&address);
        Server::serve(listener, address, scripts)
    }

    pub fn requests(&self) -> Vec<Received> {
        self.received.lock().unwrap().clone()
    }
}

fn receive(stream: &TcpStream) -> Option<Received> {
    let mut reader = BufReader::new(stream);
    let mut head = String::new();
    while !head.ends_with("\r\n\r\n") {
        if reader.read_line(&mut head).ok()? == 0 {
            return None;
        }
    }
    let mut request = Received {
        head,
        body: String::new(),
    };
    let length = request
        .header("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    request.body = String::from_utf8(body).ok()?;
    Some(request)
}

/// A request with one user message and no tools.
pub fn request(text: &str) -> Request {
    Request {
        model: "test-model".into(),
        capabilities: Capabilities::default(),
        system: "Be brief.".into(),
        turns: vec![Turn::user(text)],
        tools: Vec::new(),
        effort: None,
        max_output: 1000,
    }
}

/// Runs one request and returns the answer with everything reported on the way.
pub fn collect(provider: &dyn Provider, request: &Request) -> (Result<Answer>, Vec<ModelEvent>) {
    let mut events = Vec::new();
    let answer = provider.stream(request, &Cancel::new(), &mut |event| events.push(event));
    (answer, events)
}
