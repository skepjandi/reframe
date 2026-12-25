import QtQuick

// What a helper did, step by step, and a line to ask it something more. Properties: helper (its
// name), busy (it is at work), run (the assistant's action). Function: read(name).
Modal {
    id: root
    property string helper: ""
    property bool busy: false
    property var run: function (action, args) { return ({ ok: false }) }
    property var entries: []
    property string problem: ""

    title: qsTr("What %1 did").arg(helper)
    acceptText: qsTr("Close")
    rejectText: ""

    function read(name) {
        helper = name
        problem = ""
        load()
        open()
    }
    function load() {
        var result = run("helper_chat", { helper: helper })
        entries = result.ok ? result.result.map(function (item) { return JSON.stringify(item) }) : []
        problem = result.ok ? "" : qsTr("Nothing is kept of what it did.")
    }
    function ask() {
        var result = run("tell_helper", { helper: helper, text: question.text })
        problem = result.ok ? "" : (ChatText.setup[result.error] ? ChatText.setup[result.error].title : Format.told(result.error))
        if (result.ok)
            question.text = ""
    }
    onBusyChanged: if (visible) load()
    Timer {
        interval: 1000
        repeat: true
        running: root.visible && root.busy
        onTriggered: root.load()
    }

    Column {
        x: Theme.space4
        width: parent.width - 2 * Theme.space4
        spacing: Theme.space2
        Repeater {
            model: root.entries
            ChatRow {
                required property string modelData
                width: parent.width
                entry: modelData
                run: function (action, args) {
                    return action === "details" ? root.run("helper_chat", { helper: root.helper, details: args.index }) : ({ ok: false })
                }
            }
        }
        Txt {
            visible: root.problem !== ""
            width: parent.width
            text: root.problem
            textFormat: Text.PlainText
            color: Theme.danger
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Row {
            width: parent.width
            spacing: Theme.gap
            Field {
                id: question
                width: parent.width - send.width - parent.spacing
                name: qsTr("Ask %1").arg(root.helper)
                placeholder: qsTr("Ask it something more")
                onAccepted: if (send.enabled) root.ask()
            }
            Btn {
                id: send
                text: qsTr("Ask")
                enabled: question.text.trim() !== ""
                onActivated: root.ask()
            }
        }
    }
}
