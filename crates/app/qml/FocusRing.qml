import QtQuick

// The keyboard focus ring: 2 px accent, drawn outside the control and shown instantly.
Rectangle {
    property real inset: -2
    anchors.fill: parent
    anchors.margins: inset
    radius: Theme.radiusSmall - inset
    color: Theme.transparent
    border.width: Theme.focusWidth
    border.color: Theme.accent
    visible: false
    z: 100
}
