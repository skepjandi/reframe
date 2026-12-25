import QtQuick

// A marker on the ruler: a flag whose pole is at `x`. Tapping it asks the host to seek there.
// Properties: label, color. Signals: activated(), menuRequested(x, y) (right click,
// long press or the Menu key, in window coordinates). The accessible name carries the label.
Interactive {
    id: root
    property string label: ""
    property color color: Theme.accent
    signal menuRequested(real x, real y)

    name: label !== "" ? qsTr("Marker %1").arg(label) : qsTr("Marker")
    tip: label
    implicitWidth: Theme.touch ? Theme.hitMinTouch : 20
    implicitHeight: Theme.touch ? Theme.hitMinTouch : 20
    Accessible.role: Accessible.Button

    TapHandler {
        acceptedButtons: Qt.RightButton
        onTapped: root.menuRequested(point.scenePosition.x, point.scenePosition.y)
    }
    TapHandler {
        acceptedDevices: PointerDevice.TouchScreen
        onLongPressed: root.menuRequested(point.scenePosition.x, point.scenePosition.y)
    }
    Keys.onMenuPressed: {
        var at = root.mapToItem(null, 0, root.height)
        root.menuRequested(at.x, at.y)
    }
    Icon {
        anchors.centerIn: parent
        name: "bookmark"
        size: Theme.iconSizeSmall
        color: root.selected ? Theme.text : root.color
    }
}
