import QtQuick

// A linear progress bar with optional label, percent and cancel. Properties: value (0..1),
// indeterminate, label, cancellable. Signal: canceled(). The indeterminate sweep is off under
// reduced motion (a static partial bar shows instead). `cancelName` says what the cancel button stops.
Item {
    id: root
    property real value: 0
    property bool indeterminate: false
    property string label: ""
    property bool cancellable: false
    property string cancelName: qsTr("Cancel")
    // the width at which the label is shown too
    readonly property real roomForLabel: Math.ceil(captionMetrics.width + percent.width + cancel.width) + Theme.space6 * 2
    signal canceled

    implicitHeight: Theme.controlHeight
    implicitWidth: 280
    Accessible.role: Accessible.ProgressBar
    Accessible.name: label !== "" ? label : qsTr("Progress")
    Accessible.description: indeterminate ? qsTr("Working") : qsTr("%1 percent").arg(Math.round(value * 100))

    TextMetrics { id: captionMetrics; text: root.label; font: caption.font }
    Txt {
        id: caption
        visible: root.label !== ""
        text: root.label
        anchors.left: parent.left
        anchors.verticalCenter: parent.verticalCenter
        // the whole label or none (it stays the accessible name): the bar needs the room more
        readonly property bool fits: root.roomForLabel <= root.width
        width: visible && fits ? Math.ceil(captionMetrics.advanceWidth) + 1 : 0
    }
    Rectangle {
        id: rail
        anchors.left: caption.right
        anchors.leftMargin: caption.width > 0 ? Theme.gap : 0
        anchors.right: percent.left
        anchors.rightMargin: Theme.gap
        anchors.verticalCenter: parent.verticalCenter
        height: 6
        radius: Math.min(width, height) / 2
        color: Theme.field
        border.width: Theme.borderWidth
        border.color: Theme.border
        clip: true
        Rectangle {
            id: bar
            height: parent.height
            radius: Math.min(width, height) / 2
            color: Theme.accent
            width: root.indeterminate ? parent.width * 0.3 : parent.width * Format.clamp(root.value, 0, 1)
            x: 0
            SequentialAnimation on x {
                running: root.indeterminate && !Theme.reducedMotion && root.visible
                loops: Animation.Infinite
                NumberAnimation { from: -bar.width; to: rail.width; duration: 1100; easing.type: Easing.InOutQuad }
            }
            Behavior on width {
                enabled: !root.indeterminate
                NumberAnimation { duration: Theme.durationFast }
            }
        }
    }
    Txt {
        id: percent
        mono: true
        text: root.indeterminate ? "" : Math.round(Format.clamp(root.value, 0, 1) * 100) + "%"
        horizontalAlignment: Text.AlignRight
        width: root.indeterminate ? 0 : 44
        anchors.right: cancel.left
        anchors.verticalCenter: parent.verticalCenter
    }
    IconBtn {
        id: cancel
        visible: root.cancellable
        icon: "x"
        name: root.cancelName
        size: Theme.touch ? Theme.hitMinTouch : Theme.controlHeight - 4
        width: visible ? size : 0
        anchors.right: parent.right
        anchors.verticalCenter: parent.verticalCenter
        onActivated: root.canceled()
    }
}
