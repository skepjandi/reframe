import QtQuick

// The choice to work with an agent the user already has, such as Claude Code or opencode, instead of
// a provider. Properties: settings (the published JSON), run (the assistant's action). Signal:
// linkRequested(address).
Column {
    id: root
    property var settings: ({ agent: null })
    property var run: function (action, args) { return ({ ok: false }) }
    // null until the user looks
    property var found: null
    property string problem: ""
    readonly property var chosen: settings.agent || null
    readonly property var problems: ({
        not_installed: qsTr("This program was not found on this computer."),
        needs_node: qsTr("This agent connects through a small program that needs Node.js. Install Node.js and look again."),
        no_command: qsTr("This is not a command. Example: omp acp")
    })
    signal linkRequested(string address)
    spacing: Theme.space2

    function choose(args) {
        var result = run("choose_agent", args)
        problem = result.ok ? "" : (problems[result.error] || Format.told(result.error))
    }

    component Hint: Txt {
        width: parent.width
        muted: true
        textFormat: Text.PlainText
        wrapMode: Text.WordWrap
        elide: Text.ElideNone
    }

    Txt {
        width: parent.width
        text: qsTr("An agent you already have")
        font.weight: Font.DemiBold
        Accessible.role: Accessible.Heading
    }
    Hint { text: qsTr("Claude Code, Codex, Gemini CLI, opencode or another one on this computer can work in this chat, with the account you have there. It needs no key here.") }

    // ---- one is chosen
    Hint {
        visible: root.chosen !== null && !root.chosen.agreed
        color: Theme.text
        text: qsTr("It is a program of its own with the same access to this computer as you have. reframe decides what it does in the project, and you can undo that. It does not decide what else the program does. What the program reads goes to its own provider.")
    }
    Btn {
        visible: root.chosen !== null && !root.chosen.agreed
        width: parent.width
        variant: "primary"
        text: qsTr("Start it with my next message")
        onActivated: root.run("agree_agent", {})
    }
    Btn {
        visible: root.chosen !== null
        width: parent.width
        text: qsTr("Use a provider instead")
        onActivated: {
            var result = root.run("leave_agent", {})
            root.problem = result.ok ? "" : Format.told(result.error)
        }
    }

    // ---- choosing
    Btn {
        visible: root.chosen === null
        text: root.found === null ? qsTr("Look for agents on this computer") : qsTr("Look again")
        onActivated: root.found = root.run("find_agents", {}).result || []
    }
    Repeater {
        model: root.chosen === null && root.found !== null ? root.found : []
        Item {
            id: row
            required property var modelData
            readonly property bool usable: modelData.state === "ready"
            width: root.width
            height: Math.max(about.implicitHeight, Theme.controlHeight) + Theme.space1
            Column {
                id: about
                anchors.left: parent.left
                anchors.right: use.left
                anchors.rightMargin: Theme.space2
                anchors.verticalCenter: parent.verticalCenter
                Txt { width: parent.width; text: row.modelData.name; font.weight: Font.Medium }
                Txt {
                    width: parent.width
                    muted: true
                    small: true
                    wrapMode: Text.Wrap
                    elide: Text.ElideNone
                    textFormat: Text.PlainText
                    text: !row.usable ? (row.modelData.state === "needs_node" ? qsTr("Needs Node.js to connect") : qsTr("Not found on this computer"))
                          : row.modelData.command + (row.modelData.downloads ? qsTr(". The first start downloads this program") : "")
                }
            }
            Btn {
                id: use
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                text: row.usable ? qsTr("Use") : qsTr("How to install")
                Accessible.name: text + " " + row.modelData.name
                onActivated: row.usable ? root.choose({ id: row.modelData.id }) : root.linkRequested(row.modelData.help)
            }
        }
    }
    Field {
        visible: root.chosen === null && root.found !== null
        width: parent.width
        name: qsTr("Other command")
        placeholder: qsTr("Another agent that speaks ACP, such as: omp acp")
        onAccepted: root.choose({ id: "other", command: text })
    }
    Hint { visible: root.problem !== ""; text: root.problem; color: Theme.danger }
}
