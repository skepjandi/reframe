import QtQuick

// The user's own MCP servers for the agent: add one, sign in, look at its tools, and choose what the
// agent may do with each. Properties: servers (from the published settings), hasProject, run (the
// assistant's action). Signal: linkRequested(address).
Modal {
    id: root
    property var servers: []
    property bool hasProject: false
    property bool programs: Qt.platform.os !== "ios" && Qt.platform.os !== "android"
    property var run: function (action, args) { return ({ ok: false }) }
    property bool program: false
    readonly property var choices: [{ value: "ask", label: qsTr("Ask every time") }, { value: "repeat", label: qsTr("Can be allowed for a conversation") },
                                    { value: "off", label: qsTr("Off") }]
    signal linkRequested(string address)

    title: qsTr("Servers for the agent")
    acceptText: qsTr("Done")
    rejectText: ""

    function add() {
        var given = { name: name.text }
        given[program ? "command" : "address"] = place.text
        if (run("add_server", given).ok) {
            name.text = ""
            place.text = ""
        }
    }

    component Hint: Txt {
        width: parent.width
        muted: true
        textFormat: Text.PlainText
        wrapMode: Text.WordWrap
        elide: Text.ElideNone
    }

    Column {
        x: Theme.space4
        width: parent.width - 2 * Theme.space4
        spacing: Theme.space4

        Hint { text: qsTr("Tools of others that speak the Model Context Protocol: stock libraries, voice services, a server of your team. Before anything is sent there, you see exactly what it is. Add only servers you trust: what they answer is read by the agent.") }
        Column {
            width: parent.width
            spacing: Theme.space2
            Segmented {
                visible: root.programs
                width: parent.width
                name: qsTr("Where the server is")
                model: [{ value: false, label: qsTr("On the web") }, { value: true, label: qsTr("A program on this computer") }]
                selection: root.program ? 1 : 0
                onPicked: (index, value) => root.program = value
            }
            Field { id: name; width: parent.width; name: qsTr("Name"); placeholder: qsTr("Name") }
            Field {
                id: place
                width: parent.width
                name: root.program ? qsTr("Command") : qsTr("Address")
                placeholder: root.program ? qsTr("npx -y some-server") : "https://example.com/mcp"
                onAccepted: root.add()
            }
            Hint { visible: root.program; text: qsTr("The program runs with your rights on this computer, outside of reframe's control.") }
            Btn {
                text: qsTr("Add")
                name: qsTr("Add the server")
                enabled: name.text.trim() !== "" && place.text.trim() !== ""
                onActivated: root.add()
            }
        }
        Repeater {
            model: root.servers
            Column {
                id: server
                required property var modelData
                readonly property bool fresh: modelData.tools.some(function (tool) { return tool.state !== "known" })
                width: parent.width
                spacing: Theme.space2
                Txt {
                    width: parent.width
                    text: server.modelData.name
                    textFormat: Text.PlainText
                    font.weight: Font.DemiBold
                    Accessible.role: Accessible.Heading
                }
                Hint { text: server.modelData.place; wrapMode: Text.WrapAnywhere }
                Progress {
                    visible: server.modelData.busy !== null
                    width: parent.width
                    label: server.modelData.busy === "signing_in" ? qsTr("Waiting for you to sign in") : qsTr("Connecting")
                    indeterminate: true
                    cancellable: true
                    onCanceled: root.run("stop_server", { server: server.modelData.id })
                }
                Btn {
                    visible: server.modelData.url !== null
                    text: qsTr("Open the page to sign in")
                    icon: "external-link"
                    onActivated: root.linkRequested(server.modelData.url)
                }
                Hint {
                    visible: server.modelData.error !== null
                    text: server.modelData.error !== null ? qsTr("It did not work: %1.").arg(Format.told(server.modelData.error)) : ""
                    color: Theme.danger
                }
                Toggle {
                    text: qsTr("Let the agent use it")
                    name: qsTr("Let the agent use %1").arg(server.modelData.name)
                    follows: server.modelData.on
                    onToggled: on => root.run("switch_server", { server: server.modelData.id, on: on })
                }
                Toggle {
                    visible: root.hasProject && server.modelData.on
                    text: qsTr("In this project")
                    name: qsTr("Use %1 in this project").arg(server.modelData.name)
                    follows: server.modelData.on_here
                    onToggled: on => root.run("switch_server", { server: server.modelData.id, on: on, here: true })
                }
                Repeater {
                    model: server.modelData.tools
                    Column {
                        id: tool
                        required property var modelData
                        width: server.width
                        spacing: Theme.space1
                        Txt {
                            width: parent.width
                            text: tool.modelData.name + (tool.modelData.state === "new" ? " " + qsTr("(new)") : tool.modelData.state === "changed" ? qsTr(" (changed, not used until you look at it)") : "")
                            textFormat: Text.PlainText
                            wrapMode: Text.WrapAnywhere
                            elide: Text.ElideNone
                        }
                        Hint { visible: text !== ""; text: tool.modelData.description }
                        Dropdown {
                            visible: tool.modelData.state === "known"
                            width: parent.width
                            name: qsTr("What the agent may do with %1").arg(tool.modelData.name)
                            model: root.choices
                            selection: root.choices.findIndex(function (choice) { return choice.value === tool.modelData.trust })
                            onPicked: (index, value) => root.run("trust_server_tool", { server: server.modelData.id, tool: tool.modelData.name, trust: value })
                        }
                    }
                }
                Flow {
                    width: parent.width
                    spacing: Theme.gap
                    Btn {
                        visible: server.fresh && server.modelData.busy === null
                        text: qsTr("Use these tools")
                        name: qsTr("Use the tools of %1").arg(server.modelData.name)
                        variant: "primary"
                        onActivated: root.run("accept_server", { server: server.modelData.id })
                    }
                    Btn {
                        visible: server.modelData.busy === null
                        text: qsTr("Look again")
                        name: qsTr("Look at the tools of %1 again").arg(server.modelData.name)
                        onActivated: root.run("look_at_server", { server: server.modelData.id })
                    }
                    Btn {
                        visible: server.modelData.remote && server.modelData.busy === null
                        text: qsTr("Sign in")
                        name: qsTr("Sign in to %1").arg(server.modelData.name)
                        onActivated: root.run("sign_in_server", { server: server.modelData.id })
                    }
                    Btn {
                        text: qsTr("Remove")
                        name: qsTr("Remove %1").arg(server.modelData.name)
                        variant: "destructive"
                        onActivated: root.run("remove_server", { server: server.modelData.id })
                    }
                }
            }
        }
    }
}
