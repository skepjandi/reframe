//! The user's provider behind their consent. Every request of the agent passes here, whoever makes
//! it: the main agent, a helper, a summary. Here it is checked, noted, and only then sent.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use reframe_agent::engine::SharedProvider;
use reframe_agent::model::{
    Answer, ApiKey, Block, Cancel, ModelError, ModelEvent, ModelInfo, Provider, ProviderKind,
    Request, Result, Turn,
};
use reframe_agent::service::Service;
use serde::Serialize;

use crate::secrets::SecretStore;

const MAX_SENT: usize = 200;
const MAX_NOTED: usize = 20_000;

/// What may be sent, as the user set it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rules {
    /// The address the user agreed to.
    pub agreed: Option<String>,
    pub pictures: bool,
    pub media: bool,
}

/// How much of each kind a request held.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Kinds {
    /// Bytes of text: messages, project, transcripts.
    pub text: usize,
    pub pictures: usize,
    pub media: usize,
}

/// One request, for *What was sent*.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SentRequest {
    /// Seconds since 1970.
    pub at: u64,
    pub address: String,
    pub model: String,
    /// All of the request.
    pub whole: Kinds,
    /// The messages that were not in the request before, as text. The rest was sent before.
    pub new: String,
}

/// Shared between the settings and every provider made from them.
#[derive(Default)]
pub struct Gate {
    rules: Mutex<Rules>,
    sent: Mutex<VecDeque<SentRequest>>,
}

impl Gate {
    pub fn set(&self, rules: Rules) {
        *self.rules() = rules;
    }

    fn rules(&self) -> MutexGuard<'_, Rules> {
        self.rules.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Newest first.
    pub fn sent(&self) -> Vec<SentRequest> {
        let sent = self.sent.lock().unwrap_or_else(PoisonError::into_inner);
        sent.iter().rev().cloned().collect()
    }

    fn note(&self, address: &str, model: &str, turns: &[Turn], system: &str) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let last = turns.last().map(std::slice::from_ref).unwrap_or_default();
        let mut whole = kinds(turns);
        whole.text += system.len();
        let mut new = words(last);
        if new.len() > MAX_NOTED {
            let end = (0..=MAX_NOTED).rev().find(|at| new.is_char_boundary(*at));
            new.truncate(end.unwrap_or(0));
            new.push_str(" […]");
        }
        let request = SentRequest {
            at: now.map_or(0, |since| since.as_secs()),
            address: address.to_owned(),
            model: model.to_owned(),
            whole,
            new,
        };
        let mut sent = self.sent.lock().unwrap_or_else(PoisonError::into_inner);
        sent.push_back(request);
        if sent.len() > MAX_SENT {
            sent.pop_front();
        }
    }
}

fn each_block(turns: &[Turn], see: &mut impl FnMut(&Block)) {
    fn walk(blocks: &[Block], see: &mut impl FnMut(&Block)) {
        for block in blocks {
            see(block);
            if let Block::ToolResult(result) = block {
                walk(&result.content, see);
            }
        }
    }
    turns.iter().for_each(|turn| walk(&turn.blocks, see));
}

fn kinds(turns: &[Turn]) -> Kinds {
    let mut kinds = Kinds::default();
    each_block(turns, &mut |block| match block {
        Block::Text(text) => kinds.text += text.len(),
        Block::ToolCall(call) => kinds.text += call.arguments.to_string().len(),
        Block::Image(_) => kinds.pictures += 1,
        Block::Video(_) => kinds.media += 1,
        Block::ToolResult(_) | Block::Provider(_) => {}
    });
    kinds
}

fn words(turns: &[Turn]) -> String {
    let mut lines = Vec::new();
    each_block(turns, &mut |block| match block {
        Block::Text(text) => lines.push(text.clone()),
        Block::ToolCall(call) => lines.push(format!("{} {}", call.name, call.arguments)),
        Block::Image(media) => lines.push(format!("[picture, {} bytes]", media.data.len())),
        Block::Video(media) => lines.push(format!("[{}, {} bytes]", media.mime, media.data.len())),
        Block::ToolResult(result) => lines.push(format!("Result of {}:", result.name)),
        Block::Provider(_) => {}
    });
    lines.join("\n")
}

/// The provider the user chose. The key is read when it is needed, on the agent's thread, so a key
/// that was replaced or deleted counts at once.
pub struct Chosen {
    pub service: Service,
    pub address: String,
    pub secrets: Arc<dyn SecretStore>,
    pub gate: Arc<Gate>,
}

impl Chosen {
    fn connect(&self) -> Result<SharedProvider> {
        if self.gate.rules().agreed.as_deref() != Some(&self.address) {
            return Err(ModelError::NotAllowed);
        }
        let key = self.secrets.get(self.service.id()).ok().flatten();
        let key = key.map(|key| ApiKey::new(key.as_str())).transpose()?;
        self.service.connect(Some(&self.address), key)
    }

    /// Leaves out what the user does not send. The tools that make pictures are not offered then,
    /// so this only matters for what was in the conversation before.
    fn allowed(&self, request: &Request) -> Request {
        let rules = self.gate.rules().clone();
        let mut request = request.clone();
        for turn in &mut request.turns {
            strip(&mut turn.blocks, &rules);
        }
        request
    }
}

fn strip(blocks: &mut [Block], rules: &Rules) {
    for block in blocks {
        match block {
            Block::Image(_) if !rules.pictures => {
                *block = Block::Text("[a picture the user does not send]".to_owned());
            }
            Block::Video(_) if !rules.media => {
                *block = Block::Text("[a recording the user does not send]".to_owned());
            }
            Block::ToolResult(result) => strip(&mut result.content, rules),
            _ => {}
        }
    }
}

impl Provider for Chosen {
    fn kind(&self) -> ProviderKind {
        match self.service {
            Service::Anthropic => ProviderKind::Anthropic,
            Service::OpenAi => ProviderKind::OpenAi,
            Service::Gemini => ProviderKind::Gemini,
            Service::OpenRouter | Service::Ollama | Service::LmStudio | Service::Custom => {
                ProviderKind::Compatible
            }
        }
    }

    fn stream(
        &self,
        request: &Request,
        cancel: &Cancel,
        on_event: &mut dyn FnMut(ModelEvent),
    ) -> Result<Answer> {
        let provider = self.connect()?;
        let request = self.allowed(request);
        self.gate.note(
            &self.address,
            &request.model,
            &request.turns,
            &request.system,
        );
        provider.stream(&request, cancel, on_event)
    }

    /// Asks only for the list of models, which the user does to test the connection. It carries the
    /// key and nothing of the project, so it needs no consent.
    fn models(&self, cancel: &Cancel) -> Result<Vec<ModelInfo>> {
        let key = self.secrets.get(self.service.id()).ok().flatten();
        let key = key.map(|key| ApiKey::new(key.as_str())).transpose()?;
        self.service
            .connect(Some(&self.address), key)?
            .models(cancel)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::net::TcpListener;
    use std::time::Duration;

    use reframe_agent::model::{Capabilities, Media, Role};

    use super::*;
    use crate::secrets::SessionStore;

    fn request(blocks: Vec<Block>) -> Request {
        Request {
            model: "m".into(),
            capabilities: Capabilities {
                images: true,
                ..Capabilities::default()
            },
            system: "s".into(),
            turns: vec![Turn {
                role: Role::User,
                blocks,
            }],
            tools: Vec::new(),
            effort: None,
            max_output: 10,
        }
    }

    fn chosen(address: String) -> Chosen {
        Chosen {
            service: Service::Custom,
            address,
            secrets: Arc::new(SessionStore::default()),
            gate: Arc::default(),
        }
    }

    /// Everything that arrives on a connection within a moment.
    fn received(listener: &TcpListener) -> Option<String> {
        listener.set_nonblocking(true).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        let (mut stream, _) = listener.accept().ok()?;
        stream
            .set_read_timeout(Some(Duration::from_millis(200)))
            .unwrap();
        stream.set_nonblocking(false).unwrap();
        let mut bytes = Vec::new();
        let mut part = [0; 65536];
        while let Ok(count) = stream.read(&mut part) {
            if count == 0 {
                break;
            }
            bytes.extend_from_slice(&part[..count]);
        }
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    fn picture() -> Block {
        Block::Image(Media {
            mime: "image/jpeg".into(),
            data: Arc::from(&b"face"[..]),
        })
    }

    #[test]
    fn nothing_is_sent_before_or_after_consent() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/v1", listener.local_addr().unwrap());
        let chosen = chosen(address.clone());
        let send = || {
            let cancel = Cancel::new();
            let stop = cancel.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(500));
                stop.cancel();
            });
            chosen.stream(
                &request(vec![Block::Text("hi".into()), picture()]),
                &cancel,
                &mut |_| (),
            )
        };
        let refused = |rules: Rules| {
            chosen.gate.set(rules);
            assert_eq!(send().err(), Some(ModelError::NotAllowed));
            assert_eq!(received(&listener), None);
        };
        refused(Rules::default());
        refused(Rules {
            agreed: Some("https://other.example/v1".into()),
            ..Rules::default()
        });
        assert!(chosen.gate.sent().is_empty());

        chosen.gate.set(Rules {
            agreed: Some(address.clone()),
            ..Rules::default()
        });
        std::thread::scope(|scope| {
            let sending = scope.spawn(send);
            let seen = received(&listener).unwrap();
            assert!(seen.contains("hi") && seen.contains("does not send"));
            assert!(!seen.contains("ZmFjZQ"), "the picture stays here");
            let _ = sending.join().unwrap();
        });
        let sent = chosen.gate.sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(
            (sent[0].whole.pictures, sent[0].address.as_str()),
            (0, address.as_str())
        );
        assert!(sent[0].new.contains("hi"));

        refused(Rules::default());
    }
}
