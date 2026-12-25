import QtQuick

// The keyframe toggle. `keyframeState`: "off" (no keyframe on this property), "on" (a keyframe at the
// playhead) or "between" (animated, none here). Signal: toggled() when added or removed.
// The shape is also named by state for screen readers; color is never the only cue.
Interactive {
    id: root
    property string keyframeState: "off"

    name: qsTr("Keyframe")
    tip: keyframeState === "on" ? qsTr("Remove keyframe") : qsTr("Add keyframe")
    implicitWidth: Theme.touch ? Theme.hitMinTouch : Theme.iconSizeLarge
    implicitHeight: implicitWidth
    Accessible.role: Accessible.CheckBox
    Accessible.checkable: true
    Accessible.checked: keyframeState === "on"
    Accessible.description: qsTr("Keyframe %1").arg(keyframeState)
    signal toggled
    onActivated: toggled()

    Rectangle {
        anchors.centerIn: parent
        width: Theme.iconSizeSmall - Theme.borderWidth * 2
        height: width
        rotation: 45
        radius: width / 6
        color: root.keyframeState === "on" ? Theme.accent
               : (root.keyframeState === "between" ? Theme.selectedFill : Theme.transparent)
        border.width: Theme.focusWidth - 0.5
        border.color: root.keyframeState === "off" ? (root.hovered ? Theme.text : Theme.muted) : Theme.accent
    }
}
