import QtQuick
import QtQuick.Shapes

// A small drawing of a mask's shape (rectangle, circle, linear, mirror, heart, star) or, with {w, h}, of a
// picture's proportions. Properties: shape, size (its longer side), color.
Item {
    id: root
    property var shape: ""
    property real size: Theme.iconSizeLarge
    property color color: Theme.muted
    readonly property var _ratio: typeof shape === "object" ? shape : { w: 1, h: shape === "rectangle" ? 0.7 : 1 }
    implicitWidth: size * Math.min(1, _ratio.w / _ratio.h)
    implicitHeight: size * Math.min(1, _ratio.h / _ratio.w)

    Rectangle {
        anchors.fill: parent
        visible: typeof root.shape === "object" || root.shape === "rectangle" || root.shape === "circle"
        color: Theme.transparent
        radius: root.shape === "circle" ? width / 2 : 2
        border.width: Theme.focusWidth
        border.color: root.color
    }
    // what is kept beside a line, or between two
    Rectangle {
        visible: root.shape === "linear" || root.shape === "mirror"
        width: parent.width
        height: parent.height / 2
        y: root.shape === "mirror" ? height / 2 : height
        color: root.color
    }
    Shape {
        anchors.fill: parent
        visible: root.shape === "heart" || root.shape === "star"
        preferredRendererType: Shape.CurveRenderer
        ShapePath {
            strokeWidth: Theme.focusWidth
            strokeColor: root.color
            fillColor: Theme.transparent
            joinStyle: ShapePath.RoundJoin
            scale: Qt.size(root.width / 24, root.height / 24)
            PathSvg {
                path: root.shape === "heart" ? "M12 21C5 15.5 2 12 2 8a5 5 0 0 1 10-1.5A5 5 0 0 1 22 8c0 4-3 7.5-10 13Z"
                                             : "M12 2l3 7 7.5.6-5.7 4.9 1.8 7.5L12 18l-6.600 4 1.800-7.500L1.500 9.600 9 9Z"
            }
        }
    }
}
