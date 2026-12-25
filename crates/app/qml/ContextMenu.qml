import QtQuick

// A context menu for `target`: right-click on desktop, long-press on touch. `model` as PopupMenu.
// Signal: triggered(int index, var entry). Also openable with open(x, y) in window coordinates.
Item {
    id: root
    property Item target: parent
    property var model: []
    property string name: qsTr("Context menu")
    signal triggered(int index, var entry)

    function open(x, y) {
        menu.popupAt(x, y)
    }

    visible: false
    TapHandler {
        parent: root.target
        acceptedButtons: Qt.RightButton
        onTapped: root.open(point.scenePosition.x, point.scenePosition.y)
    }
    TapHandler {
        parent: root.target
        acceptedDevices: PointerDevice.TouchScreen
        onLongPressed: root.open(point.scenePosition.x, point.scenePosition.y)
    }
    PopupMenu {
        id: menu
        model: root.model
        name: root.name
        onTriggered: (index, entry) => root.triggered(index, entry)
    }
}
