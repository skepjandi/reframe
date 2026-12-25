import QtQuick

// A note about the user's taste that the agent would like to keep. Only the user keeps one.
// Property: item (the published proposal). Signal: decided(keep).
Rectangle {
    id: root
    property var item: ({})
    readonly property bool open: item.kept === null
    signal decided(bool keep)

    implicitHeight: body.implicitHeight + 2 * Theme.space2
    radius: Theme.radius
    color: open ? Theme.raised : Theme.transparent
    Accessible.role: Accessible.Grouping
    Accessible.name: qsTr("Remember “%1”?").arg(item.note)
    Column {
        id: body
        x: root.open ? Theme.pad : 0
        y: Theme.space2
        width: parent.width - 2 * x
        spacing: Theme.space1
        Txt {
            width: parent.width
            text: root.open ? (root.item.everywhere ? qsTr("Remember this for all your videos?") : qsTr("Remember this for this project?"))
                            : (root.item.kept ? qsTr("Remembered: %1") : qsTr("Not remembered: %1")).arg(root.item.note)
            textFormat: Text.PlainText
            muted: true
            small: true
            wrapMode: Text.Wrap
            elide: Text.ElideNone
        }
        Txt {
            visible: root.open
            width: parent.width
            text: root.item.note
            textFormat: Text.PlainText
            font.weight: Font.Medium
            wrapMode: Text.Wrap
            elide: Text.ElideNone
        }
        Txt {
            visible: root.open
            width: parent.width
            text: qsTr("You wrote: “%1”").arg(root.item.quote)
            textFormat: Text.PlainText
            muted: true
            small: true
            wrapMode: Text.Wrap
            elide: Text.ElideNone
        }
        Row {
            visible: root.open
            spacing: Theme.space1
            Btn { text: qsTr("Remember"); icon: "check"; onActivated: root.decided(true) }
            Btn { text: qsTr("No"); variant: "ghost"; name: qsTr("Do not remember"); onActivated: root.decided(false) }
        }
    }
}
