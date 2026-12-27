//! What the user chose, in `agent.json` in the app's settings folder. Never a key.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use reframe_agent::engine::Price;
use reframe_agent::model::{Capabilities, Effort};
use reframe_agent::service::Service;
use reframe_tools::policy::Mode;
use serde::{Deserialize, Serialize};

const FILE: &str = "agent.json";
const MAX_BYTES: u64 = 1 << 20;

/// A model the user chose, with what the provider said about it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub capabilities: Capabilities,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price: Option<Price>,
}

/// One provider the user set up.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Provider {
    /// Only for a server of the user's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<Model>,
    /// A cheaper one for helpers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub helper: Option<Model>,
    /// The address the user agreed to send to. Another address asks again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agreed: Option<String>,
}

/// In [`Choice`]: a command the user typed.
pub const OTHER: &str = "other";

/// Which agent the user chose instead of a provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    /// One that reframe knows, or [`OTHER`].
    pub id: String,
    /// What the user typed, for [`OTHER`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// The user has read that it is a program of its own with their rights. Another choice asks
    /// again.
    #[serde(default)]
    pub agreed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub service: Option<Service>,
    pub providers: BTreeMap<Service, Provider>,
    /// Still pictures may be sent.
    pub pictures: bool,
    /// Video and sound themselves may be sent.
    pub media: bool,
    pub effort: Option<Effort>,
    /// The most one turn may cost, in cents.
    pub cents: Option<u32>,
    pub mode: Mode,
    /// The agent may let the user choose between versions.
    pub versions: bool,
    /// Other programs may connect to the open project.
    pub connect: bool,
    /// Works in the chat instead of a provider. Only on a desktop.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outside: Option<Choice>,
    /// The agent has first cuts reviewed without being asked.
    pub reviews: bool,
    /// Newer versions of the community skills are loaded when the app starts, once a day at most.
    pub skill_updates: bool,
    /// When that was done last, in seconds since 1970.
    pub skills_checked: u64,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            service: None,
            providers: BTreeMap::new(),
            pictures: true,
            media: false,
            effort: None,
            cents: Some(100),
            mode: Mode::Edit,
            versions: true,
            connect: false,
            outside: None,
            reviews: false,
            skill_updates: false,
            skills_checked: 0,
        }
    }
}

impl Settings {
    /// The settings in `folder`. A file that cannot be read counts as none: nothing in it is
    /// needed to edit, and nothing is sent before the user agreed again.
    pub fn load(folder: &Path) -> Settings {
        let file = folder.join(FILE);
        let small = fs::metadata(&file).is_ok_and(|meta| meta.len() <= MAX_BYTES);
        let text = small.then(|| fs::read_to_string(&file).ok()).flatten();
        text.and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, folder: &Path) -> io::Result<()> {
        fs::create_dir_all(folder)?;
        let text = serde_json::to_string_pretty(self).map_err(io::Error::other)?;
        let part = folder.join(format!("{FILE}.part"));
        fs::write(&part, text)?;
        fs::rename(part, folder.join(FILE))
    }

    pub fn provider(&self) -> Option<(Service, &Provider)> {
        let service = self.service?;
        Some((service, self.providers.get(&service)?))
    }

    /// Where requests of the chosen provider go.
    pub fn address(&self) -> Option<&str> {
        let (service, provider) = self.provider()?;
        let own = provider
            .address
            .as_deref()
            .filter(|_| service.takes_address());
        own.or(service.address())
    }

    /// Whether the user agreed to send to where requests go now.
    pub fn agreed(&self) -> bool {
        let agreed = self
            .provider()
            .and_then(|(_, provider)| provider.agreed.as_deref());
        agreed.is_some() && agreed == self.address()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_and_damage_means_none() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(Settings::load(folder.path()), Settings::default());
        let mut settings = Settings {
            service: Some(Service::Ollama),
            media: true,
            ..Settings::default()
        };
        let provider = settings.providers.entry(Service::Ollama).or_default();
        provider.address = Some("http://192.168.1.4:11434/v1".to_owned());
        settings.save(folder.path()).unwrap();
        assert_eq!(Settings::load(folder.path()), settings);
        fs::write(folder.path().join(FILE), "{ half").unwrap();
        assert_eq!(Settings::load(folder.path()), Settings::default());
    }

    #[test]
    fn agreeing_counts_for_one_address() {
        let mut settings = Settings {
            service: Some(Service::Custom),
            ..Settings::default()
        };
        assert!(!settings.agreed());
        let mut set = |address: &str, agreed: Option<&str>| {
            let provider = settings.providers.entry(Service::Custom).or_default();
            provider.address = Some(address.to_owned());
            provider.agreed = agreed.map(str::to_owned);
            settings.agreed()
        };
        assert!(set("https://a.example/v1", Some("https://a.example/v1")));
        assert!(!set("https://b.example/v1", Some("https://a.example/v1")));
        assert!(!set("https://b.example/v1", None));
    }
}
