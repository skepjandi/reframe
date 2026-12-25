import QtQuick

// Everything about the AI provider: who, the key, the model, what is sent, the limit, what was sent
// and the switch for other programs. A key can be set and deleted, never read. Properties: settings
// (the published JSON), run (the assistant's action). Signal: linkRequested(address).
Modal {
    id: root
    property var settings: ({ services: [], models: [], test: { state: "none" }, connect: { available: false } })
    property var run: function (action, args) { return ({ ok: false }) }
    property var requests: null
    // the user's own agent does the work instead of a provider
    readonly property bool own: !!settings.agent
    readonly property var service: {
        if (own)
            return null
        for (var i = 0; i < settings.services.length; i++)
            if (settings.services[i].id === settings.service)
                return settings.services[i]
        return null
    }
    readonly property var limits: [0, 25, 100, 500, 2000]
    readonly property bool usable: service !== null && !!settings.address && (settings.has_key || !service.needs_key)
    signal linkRequested(string address)
    signal serversRequested
    readonly property var making: settings.making || ({ on: false, has_key: false, provider: "", cents: 0, limit: 200, notes: [] })
    readonly property var makingLimits: [100, 200, 500, 1000, 2500]

    title: "AI settings"
    acceptText: "Done"
    rejectText: ""
    onClosed: requests = null

    component Heading: Txt {
        width: parent.width
        font.weight: Font.DemiBold
        Accessible.role: Accessible.Heading
    }
    component Hint: Txt {
        width: parent.width
        muted: true
        wrapMode: Text.WordWrap
        elide: Text.ElideNone
    }

    Column {
        x: Theme.space4
        width: parent.width - 2 * Theme.space4
        spacing: Theme.space2

        OwnAgent {
            visible: root.settings.connect.available
            width: parent.width
            settings: root.settings
            run: root.run
            onLinkRequested: address => root.linkRequested(address)
        }

        Heading { visible: !root.own; text: "Provider"; topPadding: Theme.space2 }
        Hint { visible: !root.own; text: "Your messages go from this device straight to the provider you choose. It charges your account there. Without one, everything else in the app works as before." }
        Dropdown {
            visible: !root.own
            width: parent.width
            name: "Provider"
            placeholder: "Choose a provider"
            model: root.settings.services.map(function (s) { return { value: s.id, label: s.name } })
            selection: root.settings.services.findIndex(function (s) { return s.id === root.settings.service })
            onPicked: (index, value) => root.run("choose_service", { service: value })
        }
        Field {
            visible: root.service !== null && root.service.takes_address
            width: parent.width
            name: "Address"
            placeholder: "https://example.com/v1"
            follows: root.settings.address || ""
            onCommitted: text => root.run("set_address", { address: text })
        }
        Btn {
            visible: root.service !== null && root.service.signs_in && !root.settings.has_key
            width: parent.width
            text: root.settings.signing_in ? "Waiting for the browser. Cancel" : "Sign in with " + (root.service ? root.service.name : "")
            icon: "external-link"
            onActivated: {
                if (root.settings.signing_in) {
                    root.run("stop_sign_in", {})
                    return
                }
                var result = root.run("sign_in", {})
                if (result.ok)
                    root.linkRequested(result.result.url)
            }
        }
        Hint {
            visible: !root.own && !!root.settings.key_store
            color: Theme.danger
            text: root.settings.key_store === "locked"
                  ? "The system's key store is locked or refused access. Unlock it and choose the provider again."
                  : "This system has no key store. On Linux, install and start a Secret Service such as GNOME Keyring or KWallet. The app never writes keys to a file."
        }
        Btn {
            visible: !root.own && !!root.settings.key_store
            text: "Keep keys until the app closes"
            onActivated: root.run("keep_for_session", {})
        }
        Row {
            visible: root.service !== null && !root.settings.key_store
            width: parent.width
            spacing: Theme.gap
            Field {
                id: key
                visible: !root.settings.has_key
                width: parent.width - save.width - parent.spacing
                name: "Key"
                password: true
                placeholder: root.service !== null && !root.service.needs_key ? "Key, if the server wants one" : "Paste your key"
                onAccepted: save.activate()
            }
            Btn {
                id: save
                visible: key.visible
                text: "Save"
                enabled: key.text.trim() !== ""
                onActivated: {
                    var given = key.text
                    key.text = ""
                    root.run("set_key", { key: given })
                }
            }
            Txt {
                visible: root.settings.has_key === true
                width: parent.width - remove.width - parent.spacing
                height: Theme.controlHeight
                text: "A key is kept in the system's key store"
                muted: true
            }
            Btn {
                id: remove
                visible: root.settings.has_key === true
                text: "Delete key"
                variant: "destructive"
                onActivated: root.run("delete_key", {})
            }
        }

        Heading { visible: root.usable; text: "Model"; topPadding: Theme.space2 }
        Row {
            visible: root.usable
            width: parent.width
            spacing: Theme.gap
            Dropdown {
                width: parent.width - test.width - parent.spacing
                name: "Model"
                placeholder: root.settings.model ? root.settings.model.name : (root.settings.models.length > 0 ? "Choose a model" : "Test the connection first")
                model: root.settings.models.map(function (m) { return { value: m.id, label: m.name } })
                selection: root.settings.models.findIndex(function (m) { return !!root.settings.model && m.id === root.settings.model.id })
                enabled: root.settings.models.length > 0
                onPicked: (index, value) => root.run("choose_model", { model: value })
            }
            Btn {
                id: test
                text: root.settings.test.state === "running" ? "Testing" : "Test connection"
                enabled: root.settings.test.state !== "running"
                onActivated: root.run("test", {})
            }
        }
        Dropdown {
            visible: root.usable
            width: parent.width
            name: "Model for helpers"
            placeholder: root.settings.helper ? "Helpers: " + root.settings.helper.name : "Helpers use the same model"
            model: [{ value: "", label: "Helpers use the same model" }].concat(root.settings.models.map(function (m) { return { value: m.id, label: "Helpers: " + m.name } }))
            selection: root.settings.helper ? 1 + root.settings.models.findIndex(function (m) { return m.id === root.settings.helper.id }) : 0
            enabled: root.settings.models.length > 0
            onPicked: (index, value) => root.run("choose_model", { model: value, helper: true })
        }
        Hint {
            visible: root.usable
            small: true
            text: "Helpers read long footage and make drafts beside the agent. A cheaper model is often enough for reading."
        }
        Toggle {
            visible: root.usable
            text: "Have every first cut reviewed"
            follows: root.settings.reviews === true
            onToggled: on => root.run("set_reviews", { on: on })
        }
        Hint {
            visible: root.usable
            small: true
            text: "A second agent that did not make the edit watches it and notes what to improve. This costs more. You can also ask for one review under any answer."
        }
        Hint {
            visible: root.settings.test.state === "failed" || root.settings.test.state === "ok"
            text: root.settings.test.state === "ok" ? "The connection works." : ChatText.failure(root.settings.test.code)
            color: root.settings.test.state === "ok" ? Theme.success : Theme.danger
        }

        Heading { visible: root.usable; text: "What is sent"; topPadding: Theme.space2 }
        Hint {
            visible: root.usable
            text: "To " + (root.service ? root.service.name : "") + " (" + root.settings.address + "): your messages, the structure of the project with file names and texts, and transcripts of what is said."
                  + (root.settings.pictures ? " Also still pictures from your videos." : "") + (root.settings.media ? " Also sound and video." : "")
        }
        Toggle {
            visible: root.usable
            text: "Also send still pictures"
            follows: root.settings.pictures === true
            onToggled: on => root.run("set_sending", { pictures: on, media: root.settings.media })
        }
        Toggle {
            visible: root.usable && !!root.settings.model && root.settings.model.capabilities.video === true
            text: "Also send short parts of videos, with sound"
            follows: root.settings.media === true
            onToggled: on => root.run("set_sending", { pictures: root.settings.pictures, media: on })
        }
        Btn {
            visible: root.usable
            width: parent.width
            text: root.settings.agreed ? "Stop sending" : "Allow sending this"
            variant: root.settings.agreed ? "secondary" : "primary"
            onActivated: root.run(root.settings.agreed ? "revoke" : "accept", {})
        }
        Dropdown {
            visible: root.usable
            width: parent.width
            name: "Cost limit for one turn"
            model: root.limits.map(function (cents) { return { value: cents, label: cents === 0 ? "No cost limit" : "Stop a turn at $" + (cents / 100).toFixed(2) } })
            selection: Math.max(0, root.limits.indexOf(root.settings.cents || 0))
            onPicked: (index, value) => root.run("set_limit", { cents: value })
        }
        Hint { visible: root.usable; small: true; text: "The limit works where the price of the model is known." }
        Toggle {
            visible: root.usable
            text: "Offer versions to choose from"
            follows: root.settings.versions === true
            onToggled: on => root.run("set_versions", { on: on })
        }
        Hint { visible: root.usable; small: true; text: "For a style, an opening or a format. Making several versions costs more than one." }
        Btn {
            visible: root.usable
            variant: "ghost"
            icon: root.requests === null ? "chevron-down" : "chevron-up"
            text: "What was sent since the app started"
            onActivated: root.requests = root.requests === null ? root.run("sent", {}).result.requests : null
        }
        Hint { visible: root.requests !== null && root.requests.length === 0; text: "Nothing" }
        Repeater {
            model: root.requests || []
            ChatCode {
                required property var modelData
                width: parent.width
                title: new Date(modelData.at * 1000).toLocaleTimeString(Qt.locale(), Locale.ShortFormat) + " to " + modelData.address
                text: modelData.new
            }
        }

        Heading { visible: root.usable; text: "Tools of others"; topPadding: Theme.space2 }
        Btn {
            visible: root.usable
            text: "Servers for the agent"
            icon: "external-link"
            onActivated: root.serversRequested()
        }

        Heading { visible: root.usable; text: "Generated media"; topPadding: Theme.space2 }
        Hint { visible: root.usable; text: "Voice-overs, pictures, music and short videos from your own account with " + root.making.provider + ". You see the words and the price before each one, and what comes back is marked as generated." }
        Toggle {
            visible: root.usable
            text: "Let the agent ask for generated media"
            follows: root.making.on
            onToggled: on => root.run("switch_making", { on: on })
        }
        Field {
            visible: root.usable && root.making.on && !root.making.has_key
            width: parent.width
            name: "Key for " + root.making.provider
            placeholder: "Key for " + root.making.provider
            password: true
            onAccepted: {
                if (root.run("set_making_key", { key: text }).ok)
                    text = ""
            }
        }
        Dropdown {
            visible: root.usable && root.making.on
            width: parent.width
            name: "Cost limit for generated media in this project"
            model: root.makingLimits.map(function (cents) { return { value: cents, label: "Up to $" + (cents / 100).toFixed(2) + " in this project" } })
            selection: root.makingLimits.indexOf(root.making.limit)
            onPicked: (index, value) => root.run("set_making_limit", { cents: value })
        }
        Hint { visible: root.usable && root.making.on; small: true; text: "Used here so far: about $" + (root.making.cents / 100).toFixed(2) + ". These are estimates; your account shows what was charged." }
        Repeater {
            model: root.usable ? root.making.notes : []
            Hint { required property string modelData; text: modelData; color: Theme.danger }
        }
        Btn {
            visible: root.usable && root.making.notes.length > 0
            variant: "ghost"
            text: "I have read this"
            onActivated: root.run("forget_making_notes", {})
        }

        Heading { visible: root.settings.connect.available; text: "Other programs"; topPadding: Theme.space2 }
        Hint { visible: root.settings.connect.available; text: "An agent you already use, on this computer, can edit the open project. What it reads goes to its own provider. It cannot export without asking you." }
        Toggle {
            visible: root.settings.connect.available
            text: "Let programs with the token connect"
            follows: root.settings.connect.on === true
            onToggled: on => root.run("connect", { on: on })
        }
        Hint { visible: !!root.settings.connect.error; text: "It could not be switched on: " + root.settings.connect.error; color: Theme.danger }
        Repeater {
            model: root.settings.connect.commands || []
            ChatCode {
                required property var modelData
                width: parent.width
                title: modelData.client
                text: modelData.command
            }
        }
        Btn {
            visible: root.settings.connect.on === true
            text: "New token, and lock out the old one"
            onActivated: root.run("renew_token", {})
        }
    }
}
