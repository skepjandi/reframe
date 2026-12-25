import QtQuick

// A vendored Lucide icon tinted from a theme color. `name` is a file name from assets/icons without
// ".svg". Decorative by default (hidden from screen readers); the owning control names itself.
// Properties: name, size, color.
Item {
    id: root
    property string name: ""
    property real size: Theme.iconSize
    property color color: Theme.text

    implicitWidth: size
    implicitHeight: size
    Accessible.ignored: true

    readonly property bool valid: Icons.has(name)
    onNameChanged: if (name !== "" && !Icons.has(name)) console.warn("Icon: unknown icon", name) // not text

    Image {
        anchors.fill: parent
        source: Icons.uri(root.name, root.color)
        sourceSize: Qt.size(root.size * 2, root.size * 2)
        fillMode: Image.PreserveAspectFit
        opacity: root.color.a
        smooth: true
        asynchronous: false
    }
}
