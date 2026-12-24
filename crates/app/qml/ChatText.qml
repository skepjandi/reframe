pragma Singleton
import QtQuick

// The words for the codes the assistant reports.
QtObject {
    readonly property var _failures: ({
        bad_key: "The provider refused the key. Check it in the AI settings.",
        no_credit: "The account at the provider has no credit left.",
        rate_limited: "The provider gets too many requests right now. Try again in a minute.",
        overloaded: "The provider is overloaded. Try again in a minute.",
        context_too_long: "The conversation is too long for this model. Start a new one.",
        empty: "The model sent an empty answer. Try again.",
        declined: "The provider declined this request.",
        unknown_model: "The provider does not know this model. Choose another one in the AI settings.",
        bad_request: "The provider did not accept the request. Another model may work.",
        offline: "The provider could not be reached. Check the connection.",
        interrupted: "The connection broke. Nothing you made is lost.",
        not_understood: "The answer could not be read. Another model may work.",
        too_large: "The answer was too large.",
        bad_address: "This address cannot be used.",
        not_allowed: "Sending is not allowed. Look at the AI settings.",
        conversation: "The conversation could not be saved. Check the free space.",
        key_not_kept: "The key could not be kept."
    })
    readonly property var _limits: ({
        rounds: "The agent took many steps and stopped. Say “go on” to continue.",
        time: "This took long, so the agent stopped. Say “go on” to continue.",
        tokens: "The limit for one turn is reached. Say “go on” to continue.",
        cost: "Your cost limit for one turn is reached. Say “go on” to continue.",
        repeats: "The same step failed several times, so the agent stopped.",
        context: "The conversation is too long. Start a new one."
    })
    // Why the agent cannot work yet: what is missing, and what the button says.
    readonly property var setup: ({
        no_provider: { title: "Edit by asking for it", hint: "Say what you want and an AI model edits this project. You need an account at a provider, which charges for use. Editing by hand never needs it.", action: "Set up AI" },
        no_key: { title: "The provider needs a key", hint: "A key is a password that lets this app use your account at the provider.", action: "Add the key" },
        no_model: { title: "Choose a model", hint: "Pick which of the provider's models does the work.", action: "Choose a model" },
        no_consent: { title: "Nothing is sent yet", hint: "Look at what would be sent, and to whom, before the first message.", action: "Review" }
    })
    function failure(code) { return _failures[code] || "Something went wrong. Try again." }
    function outcome(outcome) {
        if (outcome === "finished")
            return "Done"
        if (outcome === "stopped")
            return "Stopped"
        if (outcome.limit !== undefined)
            return _limits[outcome.limit] || "A limit was reached."
        return failure(outcome.failed.code)
    }
    // What was recorded about a turn; empty when it changed nothing and left nothing open.
    function facts(facts) {
        var out = []
        if (facts.changes > 0) {
            out.push(facts.changes === 1 ? "1 change." : facts.changes + " changes.")
            if (facts.after === "nothing")
                out.push("The agent did not look at the result.")
            else if (facts.after === "seen")
                out.push("The agent looked at the result and did not check it for mistakes.")
            else if (facts.errors + facts.warnings === 0)
                out.push("Checked: no mistakes found.")
            else
                out.push("Checked: " + (facts.errors + facts.warnings === 1 ? "1 thing" : (facts.errors + facts.warnings) + " things") + " to look at.")
        }
        if (facts.open.length > 0)
            out.push("Not done: " + facts.open.join("; ") + ".")
        return out.join(" ")
    }
    function tool(name) {
        var words = name.replace(/_/g, " ")
        return words.charAt(0).toUpperCase() + words.slice(1)
    }
    function question(asked) {
        if (asked.server) return "Send this to " + asked.server + "?"
        if (asked.asks === "models") return "Download what this needs?"
        if (asked.effect === "file") return "Write a file?"
        if (asked.effect === "cost") return "This can cost money. Continue?"
        if (asked.effect === "network") return "Contact another computer?"
        return tool(asked.tool) + "?"
    }
    function cost(micros) {
        return micros === null || micros === undefined ? "" : "$" + (micros / 1000000).toFixed(micros < 100000 ? 3 : 2)
    }
}
