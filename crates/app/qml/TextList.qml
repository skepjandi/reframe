import QtQuick

// Short texts that can be added and deleted. Properties: items (texts, or { text, on } with a
// switch), name (accessible), placeholder. Signals: added(text), removed(index), switched(index, on).
Column {
    id: root
    property var items: []
    property string name: ""
    property string placeholder: ""
    signal added(string text)
    signal removed(int index)
    signal switched(int index, bool on)
    spacing: Theme.space1

    Repeater {
        model: root.items
        Item {
            id: row
            required property var modelData
            required property int index
            readonly property bool plain: typeof modelData === "string"
            readonly property string words: plain ? modelData : modelData.text
            width: root.width
            height: Math.max(Theme.controlHeight, line.implicitHeight)
            Txt {
                id: line
                anchors.left: parent.left
                anchors.right: buttons.left
                anchors.rightMargin: Theme.space1
                anchors.verticalCenter: parent.verticalCenter
                text: row.words
                textFormat: Text.PlainText
                muted: !row.plain && !row.modelData.on
                wrapMode: Text.Wrap
                elide: Text.ElideNone
            }
            Row {
                id: buttons
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                Toggle {
                    visible: !row.plain
                    name: qsTr("Use “%1”").arg(row.words)
                    follows: !row.plain && row.modelData.on === true
                    onToggled: on => root.switched(row.index, on)
                }
                IconBtn { icon: "trash"; name: qsTr("Delete “%1”").arg(row.words); onActivated: root.removed(row.index) }
            }
        }
    }
    Row {
        width: root.width
        spacing: Theme.gap
        Field {
            id: fresh
            width: parent.width - add.width - parent.spacing
            name: root.name
            placeholder: root.placeholder
            onAccepted: add.activate()
        }
        Btn {
            id: add
            text: qsTr("Add")
            name: qsTr("Add to %1").arg(root.name)
            enabled: fresh.text.trim() !== ""
            onActivated: {
                if (!enabled)
                    return
                var given = fresh.text.trim()
                fresh.text = ""
                root.added(given)
            }
        }
    }
}
