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
    Accessible.name: "Remember “" + item.note + "”?"
    Column {
        id: body
        x: root.open ? Theme.pad : 0
        y: Theme.space2
        width: parent.width - 2 * x
        spacing: Theme.space1
        Txt {
            width: parent.width
            text: root.open ? "Remember this " + (root.item.everywhere ? "for all your videos" : "for this project") + "?"
                            : (root.item.kept ? "Remembered: " : "Not remembered: ") + root.item.note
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
            text: "You wrote: “" + root.item.quote + "”"
            textFormat: Text.PlainText
            muted: true
            small: true
            wrapMode: Text.Wrap
            elide: Text.ElideNone
        }
        Row {
            visible: root.open
            spacing: Theme.space1
            Btn { text: "Remember"; icon: "check"; onActivated: root.decided(true) }
            Btn { text: "No"; variant: "ghost"; name: "Do not remember"; onActivated: root.decided(false) }
        }
    }
}
