import QtQuick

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
    Icon {
        visible: root.shape === "heart" || root.shape === "star"
        name: visible ? root.shape : "square"
        size: root.size
        color: root.color
    }
}
