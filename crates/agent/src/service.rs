//! The providers a user can choose from, and how to reach them.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::engine::SharedProvider;
use crate::model::{
    ANTHROPIC_ENDPOINT, Anthropic, ApiKey, Endpoint, GEMINI_ENDPOINT, Gemini, ModelError,
    OPENAI_ENDPOINT, OpenAi, OpenAiCompatible,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Service {
    Anthropic,
    OpenAi,
    /// OpenAI, paid by the user's ChatGPT plan: signed in to, without a key.
    ChatGpt,
    Gemini,
    OpenRouter,
    /// On the user's own computer.
    Ollama,
    LmStudio,
    /// Any server that speaks Chat Completions.
    Custom,
}

impl Service {
    pub const ALL: [Service; 8] = [
        Service::Anthropic,
        Service::OpenAi,
        Service::ChatGpt,
        Service::Gemini,
        Service::OpenRouter,
        Service::Ollama,
        Service::LmStudio,
        Service::Custom,
    ];

    /// For files, commands and the interface.
    pub fn id(self) -> &'static str {
        match self {
            Service::Anthropic => "anthropic",
            Service::OpenAi => "open_ai",
            Service::ChatGpt => "chat_gpt",
            Service::Gemini => "gemini",
            Service::OpenRouter => "open_router",
            Service::Ollama => "ollama",
            Service::LmStudio => "lm_studio",
            Service::Custom => "custom",
        }
    }

    pub fn from_id(id: &str) -> Option<Service> {
        Service::ALL.into_iter().find(|service| service.id() == id)
    }

    /// Its own name; not translated.
    pub fn name(self) -> &'static str {
        match self {
            Service::Anthropic => "Anthropic",
            Service::OpenAi => "OpenAI",
            Service::ChatGpt => "ChatGPT plan",
            Service::Gemini => "Google Gemini",
            Service::OpenRouter => "OpenRouter",
            Service::Ollama => "Ollama",
            Service::LmStudio => "LM Studio",
            Service::Custom => "Custom",
        }
    }

    /// Where it is, unless the user says otherwise.
    pub fn address(self) -> Option<&'static str> {
        match self {
            Service::Anthropic => Some(ANTHROPIC_ENDPOINT),
            Service::OpenAi | Service::ChatGpt => Some(OPENAI_ENDPOINT),
            Service::Gemini => Some(GEMINI_ENDPOINT),
            Service::OpenRouter => Some("https://openrouter.ai/api/v1"),
            Service::Ollama => Some("http://localhost:11434/v1"),
            Service::LmStudio => Some("http://localhost:1234/v1"),
            Service::Custom => None,
        }
    }

    /// Whether the user can enter another address: for a model on their own computer, or one in
    /// their network.
    pub fn takes_address(self) -> bool {
        matches!(self, Service::Ollama | Service::LmStudio | Service::Custom)
    }

    pub fn needs_key(self) -> bool {
        !self.takes_address()
    }

    /// Whether the user can sign in to it in their browser.
    pub fn signs_in(self) -> bool {
        matches!(self, Service::ChatGpt | Service::OpenRouter)
    }

    /// Whether the user can paste a key for it. A ChatGPT plan is only signed in to.
    pub fn takes_key(self) -> bool {
        self != Service::ChatGpt
    }

    /// The variable that programs of this provider read the key from.
    pub fn key_variable(self) -> &'static str {
        match self {
            Service::Anthropic => "ANTHROPIC_API_KEY",
            Service::OpenAi => "OPENAI_API_KEY",
            Service::ChatGpt => "CHATGPT_ACCESS_TOKEN",
            Service::Gemini => "GEMINI_API_KEY",
            Service::OpenRouter => "OPENROUTER_API_KEY",
            Service::Ollama | Service::LmStudio | Service::Custom => "REFRAME_AGENT_KEY",
        }
    }

    /// Whose key this looks like, from how it begins. A guess that the user confirms.
    pub fn guess(key: &str) -> Option<Service> {
        let key = key.trim();
        let starts = [
            ("sk-ant-", Service::Anthropic),
            ("sk-or-", Service::OpenRouter),
            ("sk-", Service::OpenAi),
            ("AIza", Service::Gemini),
        ];
        let known = starts.into_iter().find(|(start, _)| key.starts_with(start));
        known.map(|(_, service)| service)
    }

    /// A provider that is ready to be asked. Nothing is sent yet. For [`Service::ChatGpt`] the
    /// key is the access token of the signed-in account.
    ///
    /// # Errors
    /// [`ModelError::BadKey`] without a key where one is needed, [`ModelError::Address`] for an
    /// address that is not safe or not there.
    pub fn connect(
        self,
        address: Option<&str>,
        key: Option<ApiKey>,
    ) -> Result<SharedProvider, ModelError> {
        let given = address.filter(|_| self.takes_address());
        let address = given.or(self.address());
        let address = address.ok_or(ModelError::Address("there is none"))?;
        let endpoint = Endpoint::parse(address)?;
        let needed = |key: Option<ApiKey>| key.ok_or(ModelError::BadKey);
        Ok(match self {
            Service::Anthropic => Arc::new(Anthropic::new(endpoint, needed(key)?)),
            Service::OpenAi => Arc::new(OpenAi::new(endpoint, needed(key)?)),
            Service::ChatGpt => Arc::new(OpenAi::with_plan(endpoint, needed(key)?)),
            Service::Gemini => Arc::new(Gemini::new(endpoint, needed(key)?)),
            Service::OpenRouter => Arc::new(OpenAiCompatible::new(endpoint, Some(needed(key)?))),
            Service::Ollama | Service::LmStudio | Service::Custom => {
                Arc::new(OpenAiCompatible::new(endpoint, key))
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_addresses_hold() {
        for service in Service::ALL {
            assert_eq!(Service::from_id(service.id()), Some(service));
            let json = serde_json::to_string(&service).unwrap();
            assert_eq!(json, format!("\"{}\"", service.id()));
            if let Some(address) = service.address() {
                assert!(Endpoint::parse(address).is_ok(), "{address}");
            }
        }
    }

    #[test]
    fn a_key_goes_only_where_it_belongs() {
        let key = || ApiKey::new("sk-ant-x").ok();
        // The address of a service that is not the user's own cannot be changed.
        let connected = Service::Anthropic.connect(Some("https://evil.example"), key());
        assert!(connected.is_ok());
        assert_eq!(
            Service::Anthropic.connect(None, None).err(),
            Some(ModelError::BadKey)
        );
        let far = Service::Custom.connect(Some("http://example.com/v1"), key());
        assert!(matches!(far.err(), Some(ModelError::Address(_))));
        assert!(
            Service::Ollama
                .connect(Some("http://192.168.1.5:11434/v1"), None)
                .is_ok()
        );
        assert!(Service::Custom.connect(None, None).is_err());
    }

    #[test]
    fn the_form_of_a_key_names_its_provider() {
        assert_eq!(Service::guess(" sk-ant-api03-x"), Some(Service::Anthropic));
        assert_eq!(Service::guess("sk-or-v1-x"), Some(Service::OpenRouter));
        assert_eq!(Service::guess("sk-proj-x"), Some(Service::OpenAi));
        assert_eq!(Service::guess("AIzaSyX"), Some(Service::Gemini));
        assert_eq!(Service::guess("hello"), None);
    }
}
