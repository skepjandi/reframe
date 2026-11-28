import QtQuick

// The keyframe toggle. `keyframeState`: "off" (no keyframe on this property), "on" (a keyframe at the
// playhead) or "between" (animated, none here). Signal: toggled() when added or removed.
// The shape is also named by state for screen readers; color is never the only cue.
Interactive {
    id: root
    property string keyframeState: "off"

    name: "Keyframe"
    tip: keyframeState === "on" ? "Remove keyframe" : "Add keyframe"
    implicitWidth: Theme.touch ? Theme.hitMinTouch : 24
    implicitHeight: implicitWidth
    Accessible.role: Accessible.CheckBox
    Accessible.checkable: true
    Accessible.checked: keyframeState === "on"
    Accessible.description: "Keyframe " + keyframeState
    signal toggled
    onActivated: toggled()

    Rectangle {
        anchors.centerIn: parent
        width: Theme.iconSizeSmall - 4
        height: width
        rotation: 45
        radius: 2
        color: root.keyframeState === "on" ? Theme.accent
               : (root.keyframeState === "between" ? Theme.accentSoft : Theme.transparent)
        border.width: Theme.focusWidth - 0.5
        border.color: root.keyframeState === "off" ? (root.hovered ? Theme.text : Theme.muted) : Theme.accent
    }
}
