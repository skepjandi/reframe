import QtQuick
import QtQuick.Shapes

// A circular progress ring with the percent in the middle and optional cancel.
// Properties: value (0..1), indeterminate, size, cancellable. Signal: canceled().
// The spin is off under reduced motion.
Item {
    id: root
    property real value: 0
    property bool indeterminate: false
    property real size: 56
    property bool cancellable: false
    readonly property real _stroke: 5
    signal canceled

    implicitWidth: size
    implicitHeight: size
    Accessible.role: Accessible.ProgressBar
    Accessible.name: qsTr("Progress")
    Accessible.description: indeterminate ? qsTr("Working") : qsTr("%1 percent").arg(Math.round(value * 100))

    Shape {
        anchors.fill: parent
        preferredRendererType: Shape.CurveRenderer
        ShapePath {
            fillColor: Theme.transparent
            strokeColor: Theme.field
            strokeWidth: root._stroke
            PathAngleArc {
                centerX: root.size / 2; centerY: root.size / 2
                radiusX: (root.size - root._stroke) / 2; radiusY: radiusX
                startAngle: 0; sweepAngle: 360
            }
        }
        ShapePath {
            fillColor: Theme.transparent
            strokeColor: Theme.accent
            strokeWidth: root._stroke
            capStyle: ShapePath.RoundCap
            PathAngleArc {
                centerX: root.size / 2; centerY: root.size / 2
                radiusX: (root.size - root._stroke) / 2; radiusY: radiusX
                startAngle: -90
                sweepAngle: root.indeterminate ? 90 : 360 * Format.clamp(root.value, 0, 0.9999)
            }
        }
        RotationAnimation on rotation {
            running: root.indeterminate && !Theme.reducedMotion && root.visible
            loops: Animation.Infinite
            from: 0; to: 360; duration: 1000
        }
    }
    Txt {
        visible: !root.indeterminate && !root.cancellable
        anchors.centerIn: parent
        mono: true
        small: true
        text: Math.round(Format.clamp(root.value, 0, 1) * 100) + "%"
    }
    IconBtn {
        visible: root.cancellable
        anchors.centerIn: parent
        icon: "x"
        name: qsTr("Cancel")
        size: Math.max(Math.min(root.size - 2 * root._stroke - 4, Theme.controlHeight), Theme.touch ? Theme.hitMinTouch : 0)
        onActivated: root.canceled()
    }
}
