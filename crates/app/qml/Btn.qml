import QtQuick

// A button. Variants: "secondary" (default), "primary" (the one accent action), "ghost",
// "destructive". Properties: text, icon (optional Lucide name), variant. Signal: activated().
// Accessible name defaults to the text; states hover/pressed/focus/disabled come from Interactive.
Interactive {
    id: root
    property string text: ""
    property string icon: ""
    property string variant: "secondary"

    name: text
    implicitWidth: Math.max(Theme.controlHeight, content.implicitWidth + 2 * Theme.pad)

    readonly property bool _primary: variant === "primary"
    readonly property bool _danger: variant === "destructive"
    readonly property color _fg: _primary ? Theme.textOnAccent : (_danger ? Theme.danger : Theme.text)

    Rectangle {
        anchors.fill: parent
        radius: Theme.radiusSmall
        color: root._primary ? Theme.accent : (root.variant === "ghost" ? Theme.transparent : Theme.raised)
        border.width: (root._primary || root.variant === "ghost") ? 0 : Theme.borderWidth
        border.color: root._danger ? Theme.danger : Theme.outline
    }
    Rectangle {  // state layer
        anchors.fill: parent
        radius: Theme.radiusSmall
        color: root._primary ? (root.pressed ? Qt.rgba(0, 0, 0, 0.18) : (root.hovered ? Qt.rgba(0, 0, 0, 0.08) : Theme.transparent))
                             : root.stateLayer
    }
    Row {
        id: content
        anchors.centerIn: parent
        spacing: Theme.gap - 2
        Icon {
            visible: root.icon !== ""
            name: root.icon
            color: root._fg
            anchors.verticalCenter: parent.verticalCenter
        }
        Txt {
            visible: root.text !== ""
            text: root.text
            color: root._fg
            font.weight: Font.DemiBold
            anchors.verticalCenter: parent.verticalCenter
        }
    }
}
