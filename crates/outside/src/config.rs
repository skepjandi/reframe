//! Where a server runs and how the app reaches it.

use std::collections::BTreeMap;
use std::fmt;
use std::net::IpAddr;

use reqwest::Url;
use serde::{Deserialize, Serialize};

use crate::error::OutsideError;

/// A remote server is reached over the network. A program is started on this computer.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Place {
    Remote {
        address: String,
    },
    Program {
        program: String,
        #[serde(default)]
        arguments: Vec<String>,
        #[serde(default)]
        environment: BTreeMap<String, String>,
    },
}

/// Environment values and arguments often hold keys, so only their names and counts are printed.
impl fmt::Debug for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Place::Remote { address } => {
                f.debug_struct("Remote").field("address", address).finish()
            }
            Place::Program {
                program,
                arguments,
                environment,
            } => f
                .debug_struct("Program")
                .field("program", program)
                .field("argument_count", &arguments.len())
                .field("environment_names", &environment.keys().collect::<Vec<_>>())
                .finish(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerConfig {
    pub id: String,
    pub name: String,
    pub place: Place,
}

/// Parses a remote address. Only https is allowed, plus plain http to this device.
/// Logins in the address are refused, since they would be sent in clear text.
pub(crate) fn parse_address(address: &str) -> Result<Url, OutsideError> {
    let url =
        Url::parse(address).map_err(|_| OutsideError::NotAllowedAddress("not a web address"))?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(OutsideError::NotAllowedAddress(
            "the address must not hold a login",
        ));
    }
    match url.scheme() {
        "https" => Ok(url),
        "http" if is_loopback(&url) => Ok(url),
        "http" => Err(OutsideError::NotAllowedAddress(
            "plain http is only allowed on this device",
        )),
        _ => Err(OutsideError::NotAllowedAddress("only https is allowed")),
    }
}

pub(crate) fn is_loopback(url: &Url) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost")
        || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// Checks a program before anything runs. Phones cannot start programs.
pub(crate) fn check_program(
    program: &str,
    environment: &BTreeMap<String, String>,
) -> Result<(), OutsideError> {
    if cfg!(any(target_os = "android", target_os = "ios")) {
        return Err(OutsideError::NotOnThisDevice);
    }
    let bad_text = |text: &str| text.is_empty() || text.contains('\0');
    if bad_text(program)
        || environment
            .keys()
            .any(|key| bad_text(key) || key.contains('='))
    {
        return Err(OutsideError::Start);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn https_addresses_are_accepted() {
        assert!(parse_address("https://mcp.example.com/mcp").is_ok());
    }

    #[test]
    fn plain_http_is_only_accepted_on_this_device() {
        assert!(parse_address("http://127.0.0.1:8080/mcp").is_ok());
        assert!(parse_address("http://localhost:8080/mcp").is_ok());
        assert!(matches!(
            parse_address("http://mcp.example.com/mcp"),
            Err(OutsideError::NotAllowedAddress(_))
        ));
    }

    #[test]
    fn logins_in_the_address_are_refused() {
        assert!(matches!(
            parse_address("https://user:secret@mcp.example.com/mcp"),
            Err(OutsideError::NotAllowedAddress(_))
        ));
    }
}
