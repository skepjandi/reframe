import QtQuick

// One toast: icon by kind ("info" | "success" | "error"), message and up to two actions.
// Properties: text, kind, actions (their words). Signals: action(index), dismissed(). Shown by ToastHost.
Rectangle {
    id: root
    property string text: ""
    property string kind: "info"
    property var actions: []
    // the widest this toast may be: a phone's width minus margins
    property real maxWidth: 480
    signal action(int index)
    signal dismissed

    implicitWidth: Math.min(maxWidth, row.implicitWidth + 2 * Theme.space3)
    implicitHeight: Math.max(Theme.controlHeight + Theme.space2, row.implicitHeight + 2 * Theme.space2)
    radius: Theme.radius
    color: Theme.overlay
    border.width: Theme.borderWidth
    border.color: kind === "error" ? Theme.danger : (kind === "success" ? Theme.success : Theme.border)
    Accessible.role: Accessible.AlertMessage
    Accessible.name: (kind === "error" ? "Error: " : kind === "success" ? "Done: " : "") + text

    Row {
        id: row
        anchors.centerIn: parent
        spacing: Theme.gap
        Icon {
            name: root.kind === "error" ? "circle-exclamation-point" : (root.kind === "success" ? "circle-check" : "info")
            color: root.kind === "error" ? Theme.danger : (root.kind === "success" ? Theme.success : Theme.text)
            anchors.verticalCenter: parent.verticalCenter
        }
        Txt {
            text: root.text
            wrapMode: Text.WordWrap
            maximumLineCount: 3
            width: Math.min(implicitWidth, root.maxWidth - 2 * Theme.space3 - 2 * Theme.space2 - Theme.iconSize
                            - Theme.controlHeight - buttons.width)
            anchors.verticalCenter: parent.verticalCenter
        }
        Row {
            id: buttons
            anchors.verticalCenter: parent.verticalCenter
            Repeater {
                model: root.actions
                Btn {
                    required property int index
                    required property string modelData
                    text: modelData
                    variant: "ghost"
                    onActivated: root.action(index)
                }
            }
        }
        IconBtn {
            icon: "x"
            name: qsTr("Dismiss")
            size: Theme.controlHeight - 4
            anchors.verticalCenter: parent.verticalCenter
            onActivated: root.dismissed()
        }
    }
}
