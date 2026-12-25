import QtQuick

// A helper: its name, its task, what it does or reported, and its draft while that waits for a
// decision. Properties: item (the published helper), waits (its draft can be decided about),
// looking (the player shows the draft), working (the agent is at work), run (the assistant's
// action). Signal: readRequested().
Rectangle {
    id: root
    property var item: ({})
    property bool waits: false
    property bool looking: false
    property bool working: false
    property var run: function (action, args) { return ({ ok: false }) }
    property string problem: ""
    readonly property bool busy: item.state === "queued" || item.state === "running" || item.state === "waiting"
    signal readRequested

    function decide(action) {
        var result = run(action, { draft: item.draft })
        problem = result.ok ? "" : Format.told(result.error)
    }

    implicitHeight: body.implicitHeight + 2 * Theme.space2
    radius: Theme.radius
    color: Theme.raised
    Accessible.role: Accessible.Grouping
    Accessible.name: item.name + ", " + ChatText.helper(item)

    component Words: Txt {
        width: parent.width
        textFormat: Text.PlainText
        wrapMode: Text.Wrap
        elide: Text.ElideNone
    }

    Column {
        id: body
        x: Theme.pad
        y: Theme.space2
        width: parent.width - 2 * Theme.pad
        spacing: Theme.space1
        Item {
            width: parent.width
            height: Theme.controlHeight
            Icon {
                id: sign
                anchors.verticalCenter: parent.verticalCenter
                size: Theme.iconSizeSmall
                name: root.busy ? "circle-dot" : (root.item.state === "done" ? "check" : "circle-x")
                color: root.item.state === "failed" ? Theme.danger : (root.busy ? Theme.text : Theme.muted)
            }
            Txt {
                anchors.left: sign.right
                anchors.leftMargin: Theme.space2
                anchors.right: buttons.left
                anchors.rightMargin: Theme.space1
                anchors.verticalCenter: parent.verticalCenter
                text: root.item.name + " · " + ChatText.helper(root.item)
                textFormat: Text.PlainText
                font.weight: Font.Medium
            }
            Row {
                id: buttons
                anchors.right: parent.right
                IconBtn {
                    visible: root.busy
                    icon: "square"
                    name: qsTr("Stop %1").arg(root.item.name)
                    onActivated: root.run("stop_helper", { helper: root.item.name })
                }
                IconBtn {
                    icon: "file-text"
                    name: qsTr("What %1 did").arg(root.item.name)
                    onActivated: root.readRequested()
                }
            }
        }
        Words { text: root.item.task || ""; muted: true; maximumLineCount: 3; elide: Text.ElideRight }
        Repeater {
            model: root.item.told || []
            Words {
                required property string modelData
                text: modelData
            }
        }
        Words {
            visible: root.item.state === "failed" && !!root.item.reason
            text: Format.told(root.item.reason)
            color: Theme.danger
        }
        Flow {
            visible: root.waits
            width: parent.width
            spacing: Theme.space1
            IconBtn {
                icon: "eye"
                name: qsTr("Show the draft of %1").arg(root.item.name)
                checkable: true
                follows: root.looking
                onToggled: on => root.run("look_at_draft", on ? { draft: root.item.draft } : ({}))
            }
            Btn {
                text: qsTr("Use it")
                icon: "check"
                name: qsTr("Use the draft of %1").arg(root.item.name)
                enabled: !root.working
                onActivated: root.decide("accept_draft")
            }
            Btn {
                text: qsTr("Discard")
                variant: "ghost"
                name: qsTr("Discard the draft of %1").arg(root.item.name)
                enabled: !root.working
                onActivated: root.decide("discard_draft")
            }
        }
        Words { visible: root.problem !== ""; text: root.problem; color: Theme.danger; Accessible.role: Accessible.AlertMessage }
    }
}
