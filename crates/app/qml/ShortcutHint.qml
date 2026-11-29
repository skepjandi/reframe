import QtQuick

// Keycaps for a shortcut: "Ctrl+B" renders as two caps. Property: keys (string joined by "+"; use
// "Cmd" for the Mac command key). Decorative: the owning menu item or tooltip carries the text.
Row {
    id: root
    property string keys: ""
    spacing: Theme.space1

    Accessible.role: Accessible.StaticText
    Accessible.name: keys.replace(/\+/g, " plus ")

    Repeater {
        model: root.keys === "" ? [] : root.keys.split("+")
        delegate: Rectangle {
            required property string modelData
            height: Theme.iconSize
            width: Math.max(Theme.iconSize, cap.implicitWidth + Theme.space2)
            radius: Theme.radiusSmall - Theme.borderWidth
            color: Theme.field
            border.width: Theme.borderWidth
            border.color: Theme.outline
            Txt {
                id: cap
                anchors.centerIn: parent
                text: parent.modelData
                mono: true
                small: true
                muted: true
            }
        }
    }
}
