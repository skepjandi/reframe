pragma Singleton
import QtQuick

// The words for the codes the assistant reports.
QtObject {
    readonly property var _failures: ({
        bad_key: qsTr("The provider refused the key. Check it in the AI settings."),
        signed_out: qsTr("The sign-in ran out. Sign in again in the AI settings."),
        plan_limit: qsTr("The usage limit of your ChatGPT plan is reached. See the usage in ChatGPT's settings."),
        plan_unavailable: qsTr("This ChatGPT account cannot use its plan here. It takes a plan that includes this, and your permission when signing in."),
        no_credit: qsTr("The account at the provider has no credit left."),
        rate_limited: qsTr("The provider gets too many requests right now. Try again in a minute."),
        overloaded: qsTr("The provider is overloaded. Try again in a minute."),
        context_too_long: qsTr("The conversation is too long for this model. Start a new one."),
        empty: qsTr("The model sent an empty answer. Try again."),
        declined: qsTr("The provider declined this request."),
        unknown_model: qsTr("The provider does not know this model. Choose another one in the AI settings."),
        bad_request: qsTr("The provider did not accept the request. Another model may work."),
        offline: qsTr("The provider could not be reached. Check the connection."),
        interrupted: qsTr("The connection broke. Nothing you made is lost."),
        not_understood: qsTr("The answer could not be read. Another model may work."),
        too_large: qsTr("The answer was too large."),
        bad_address: qsTr("This address cannot be used."),
        not_allowed: qsTr("Sending is not allowed. Look at the AI settings."),
        conversation: qsTr("The conversation could not be saved. Check the free space."),
        key_not_kept: qsTr("The key could not be kept."),
        sign_in: qsTr("The agent wants you to sign in. Start it once in a terminal, sign in there, and try again."),
        unfit: qsTr("This agent cannot work in the chat."),
        agent: qsTr("The agent stopped with an error.")
    })
    readonly property var _limits: ({
        rounds: qsTr("The agent took many steps and stopped. Say “go on” to continue."),
        time: qsTr("This took long, so the agent stopped. Say “go on” to continue."),
        tokens: qsTr("The limit for one turn is reached. Say “go on” to continue."),
        cost: qsTr("Your cost limit for one turn is reached. Say “go on” to continue."),
        repeats: qsTr("The same step failed several times, so the agent stopped."),
        context: qsTr("The conversation is too long. Start a new one.")
    })
    // Why the agent cannot work yet: what is missing, and what the button says.
    readonly property var setup: ({
        no_provider: { title: qsTr("Edit by asking for it"), hint: qsTr("Say what you want and an AI model edits this project. You need an account at a provider, which charges for use. Editing by hand never needs it."), action: qsTr("Set up AI") },
        no_sign_in: { title: qsTr("Sign in to the provider"), hint: qsTr("The agent uses your ChatGPT plan once you signed in."), action: qsTr("Sign in") },
        no_key: { title: qsTr("The provider needs a key"), hint: qsTr("A key is a password that lets this app use your account at the provider."), action: qsTr("Add the key") },
        no_model: { title: qsTr("Choose a model"), hint: qsTr("Pick which of the provider's models does the work."), action: qsTr("Choose a model") },
        no_agent_consent: { title: qsTr("One more thing before it starts"), hint: qsTr("Read what your own agent may do on this computer."), action: qsTr("Review") },
        no_consent: { title: qsTr("Nothing is sent yet"), hint: qsTr("Look at what would be sent, and to whom, before the first message."), action: qsTr("Review") }
    })
    function failure(code) { return _failures[code] || qsTr("Something went wrong. Try again.") }
    function outcome(outcome) {
        if (outcome === "finished")
            return qsTr("Done")
        if (outcome === "stopped")
            return qsTr("Stopped")
        if (outcome.limit !== undefined)
            return _limits[outcome.limit] || qsTr("A limit was reached.")
        // an agent's own words say more than the code
        var own = ["agent", "unfit"].indexOf(outcome.failed.code) >= 0 && outcome.failed.message ? " " + Format.told(outcome.failed.message) : ""
        return failure(outcome.failed.code) + own
    }
    // What was recorded about a turn; empty when it changed nothing and left nothing open.
    function facts(facts) {
        var out = []
        if (facts.changes > 0) {
            out.push(facts.changes === 1 ? qsTr("1 change.") : qsTr("%n changes.", "", facts.changes))
            if (facts.after === "nothing")
                out.push(qsTr("The agent did not look at the result."))
            else if (facts.after === "seen")
                out.push(qsTr("The agent looked at the result and did not check it for mistakes."))
            else if (facts.errors + facts.warnings === 0)
                out.push(qsTr("Checked: no mistakes found."))
            else
                out.push(facts.errors + facts.warnings === 1 ? qsTr("Checked: 1 thing to look at.") : qsTr("Checked: %n things to look at.", "", facts.errors + facts.warnings))
        }
        if (facts.open.length > 0)
            out.push(qsTr("Not done: %1.").arg(facts.open.join("; ")))
        return out.join(" ")
    }
    function tool(name) {
        var words = name.replace(/_/g, " ")
        return words.charAt(0).toUpperCase() + words.slice(1)
    }
    readonly property var _helpers: ({ queued: qsTr("waiting for its turn"), running: qsTr("working"), waiting: qsTr("asks you something"), done: qsTr("done"), failed: qsTr("failed"), stopped: qsTr("stopped") })
    function helper(item) {
        return item.state === "done" && item.partial ? qsTr("ran out of budget") : _helpers[item.state] || ""
    }
    function question(asked) {
        if (asked.server) return qsTr("Send this to %1?").arg(asked.server)
        if (asked.asks === "models") return qsTr("Download what this needs?")
        if (asked.effect === "file") return qsTr("Write a file?")
        if (asked.effect === "cost") return qsTr("This can cost money. Continue?")
        if (asked.effect === "network") return qsTr("Contact another computer?")
        return tool(asked.tool) + "?"
    }
    function data(bytes) {
        return qsTr("%1 MB since the app started").arg(Format.local(Math.max(0.1, bytes / 1000000).toFixed(1)))
    }
    function cost(micros) {
        return micros === null || micros === undefined ? "" : "$" + (micros / 1000000).toFixed(micros < 100000 ? 3 : 2)
    }
}
