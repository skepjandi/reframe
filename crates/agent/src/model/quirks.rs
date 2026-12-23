//! How servers that speak Chat Completions differ, as data. A new difference is a new entry here
//! with a test, never an `if` in the adapter.

/// How a server takes the thinking effort.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EffortField {
    /// `reasoning_effort: "high"`
    ReasoningEffort,
    /// `reasoning: {"effort": "high"}`
    ReasoningObject,
}

/// Which reasoning has to come back with the next request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Replay {
    /// None: the server drops or refuses it.
    Nothing,
    /// The `reasoning_details` items, unchanged.
    Details,
    /// The `reasoning_content` text.
    Content,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Quirks {
    /// The host, or the end of it after a dot. Empty matches every server.
    pub host: &'static str,
    pub effort: EffortField,
    pub replay: Replay,
    /// The name of the field that limits the answer's length.
    pub limit: &'static str,
}

/// The first match counts; the last entry matches everything.
const TABLE: &[Quirks] = &[
    Quirks {
        host: "openrouter.ai",
        effort: EffortField::ReasoningObject,
        replay: Replay::Details,
        limit: "max_tokens",
    },
    Quirks {
        host: "api.deepseek.com",
        effort: EffortField::ReasoningEffort,
        replay: Replay::Content,
        limit: "max_tokens",
    },
    Quirks {
        host: "api.openai.com",
        effort: EffortField::ReasoningEffort,
        replay: Replay::Nothing,
        limit: "max_completion_tokens",
    },
    Quirks {
        host: "",
        effort: EffortField::ReasoningEffort,
        replay: Replay::Nothing,
        limit: "max_tokens",
    },
];

pub(crate) fn for_host(host: &str) -> &'static Quirks {
    let matches = |entry: &&Quirks| {
        entry.host.is_empty()
            || host == entry.host
            || host
                .strip_suffix(entry.host)
                .is_some_and(|rest| rest.ends_with('.'))
    };
    TABLE
        .iter()
        .find(matches)
        .unwrap_or(&TABLE[TABLE.len() - 1])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_finds_its_entry_and_a_look_alike_does_not() {
        assert_eq!(for_host("openrouter.ai").replay, Replay::Details);
        assert_eq!(for_host("eu.openrouter.ai").replay, Replay::Details);
        for host in [
            "notopenrouter.ai",
            "openrouter.ai.example.com",
            "localhost",
            "10.0.0.2",
        ] {
            assert_eq!(for_host(host).host, "", "{host}");
        }
        assert_eq!(for_host("api.openai.com").limit, "max_completion_tokens");
        assert_eq!(for_host("api.deepseek.com").replay, Replay::Content);
        assert_eq!(TABLE.iter().filter(|q| q.host.is_empty()).count(), 1);
        assert_eq!(TABLE.last().unwrap().host, "");
    }
}
