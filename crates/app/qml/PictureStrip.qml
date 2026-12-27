import QtQuick

// All pictures of the project in a row, to go from one to the next, add, name, sort and remove them.
// Properties: stills (as published with the project), open (the id of the one that is shown), revision.
// Signals: picked(id), added(), copied(id), renamed(id, name), moved(id, index), exportRequested(id),
//   removed(id). A picture is dragged to its place, or moved with Alt and the arrow keys.
Item {
    id: root
    property var stills: []
    property real open: 0
    property real revision: 0
    signal picked(real id)
    signal added
    signal copied(real id)
    signal renamed(real id, string name)
    signal moved(real id, int index)
    signal exportRequested(real id)
    signal videoRequested(real id)
    signal removed(real id)
    readonly property real cell: Theme.rowTall + Theme.space5
    implicitHeight: Theme.rowTall + Theme.space5
    Accessible.role: Accessible.List
    Accessible.name: qsTr("Pictures")

    ListView {
        id: list
        anchors.left: parent.left
        anchors.right: add.left
        height: parent.height
        orientation: ListView.Horizontal
        spacing: Theme.space1
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        model: root.stills.length
        currentIndex: root.stills.findIndex(function (still) { return still.id === root.open })
        highlightMoveDuration: Theme.durationMed
        onCurrentIndexChanged: if (currentIndex >= 0) positionViewAtIndex(currentIndex, ListView.Contain)
        delegate: Interactive {
            id: tile
            required property int index
            readonly property var still: root.stills[index] || ({ id: 0, name: "", width: 1, height: 1 })
            width: root.cell
            height: list.height
            name: still.name
            selected: still.id === root.open
            Accessible.role: Accessible.RadioButton
            Accessible.checkable: true
            Accessible.checked: selected
            z: carry.active ? 1 : 0
            transform: Translate { x: carry.active ? carry.activeTranslation.x : 0 }
            onActivated: selected ? menu.show(tile) : root.picked(still.id)
            Keys.onPressed: event => {
                if (event.key === Qt.Key_F2) naming.ask(tile.still)
                else if (event.key === Qt.Key_Delete) root.removed(tile.still.id)
                else if ((event.modifiers & Qt.AltModifier) && event.key === Qt.Key_Left && tile.index > 0) root.moved(tile.still.id, tile.index - 1)
                else if ((event.modifiers & Qt.AltModifier) && event.key === Qt.Key_Right && tile.index + 1 < root.stills.length) root.moved(tile.still.id, tile.index + 1)
                else return
                event.accepted = true
            }
            Rectangle {
                anchors.fill: parent
                radius: Theme.radiusSmall
                color: tile.selected ? Theme.selectedFill : tile.stateLayer
            }
            Image {
                x: Theme.space1
                y: Theme.space1
                width: parent.width - 2 * Theme.space1
                height: Theme.rowTall - Theme.space1
                fillMode: Image.PreserveAspectFit
                asynchronous: true
                retainWhileLoading: true
                source: tile.still.id > 0 ? "image://thumbs/still/" + tile.still.id + "/" + Math.round(2 * height) + "/" + root.revision : ""
                Accessible.ignored: true
            }
            Txt {
                anchors.bottom: parent.bottom
                anchors.bottomMargin: Theme.space1 / 2
                x: Theme.space1
                width: parent.width - 2 * Theme.space1
                horizontalAlignment: Text.AlignHCenter
                text: tile.still.name
                small: true
                Accessible.ignored: true
            }
            TapHandler {
                acceptedButtons: Qt.RightButton
                acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad // a finger has no buttons
                onTapped: menu.show(tile)
            }
            TapHandler {
                acceptedDevices: PointerDevice.TouchScreen
                onLongPressed: menu.show(tile)
            }
            DragHandler {
                id: carry
                target: null
                acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
                yAxis.enabled: false
                property real last: 0
                onActiveTranslationChanged: if (active) last = activeTranslation.x
                onActiveChanged: {
                    if (active)
                        return
                    var to = Math.max(0, Math.min(root.stills.length - 1, tile.index + Math.round(last / (root.cell + list.spacing))))
                    last = 0
                    if (to !== tile.index)
                        root.moved(tile.still.id, to)
                }
            }
        }
    }
    IconBtn {
        id: add
        anchors.right: parent.right
        anchors.verticalCenter: parent.verticalCenter
        icon: "plus"
        name: qsTr("Add an empty picture")
        onActivated: root.added()
    }
    PopupMenu {
        id: menu
        property var still: null
        property int index: 0
        function show(tile) {
            still = tile.still
            index = tile.index
            openAt(tile)
        }
        name: still ? still.name : qsTr("Picture")
        model: [{ id: "rename", label: qsTr("Rename"), icon: "pencil" }, { id: "copy", label: qsTr("Duplicate"), icon: "copy" },
                { id: "left", label: qsTr("Move to the left"), icon: "chevron-left", enabled: index > 0 },
                { id: "right", label: qsTr("Move to the right"), icon: "chevron-right", enabled: index + 1 < root.stills.length },
                { id: "export", label: qsTr("Export this one"), icon: "upload" },
                { id: "video", label: qsTr("Use in the video"), icon: "clapperboard" }, { separator: true },
                { id: "remove", label: qsTr("Delete"), icon: "trash", danger: true, enabled: root.stills.length > 1 }]
        onTriggered: (index, entry) => {
            if (entry.id === "rename") naming.ask(still)
            else if (entry.id === "copy") root.copied(still.id)
            else if (entry.id === "left") root.moved(still.id, menu.index - 1)
            else if (entry.id === "right") root.moved(still.id, menu.index + 1)
            else if (entry.id === "export") root.exportRequested(still.id)
            else if (entry.id === "video") root.videoRequested(still.id)
            else root.removed(still.id)
        }
    }
    Modal {
        id: naming
        property real still: 0
        function ask(of) {
            still = of.id
            field.text = of.name
            open()
        }
        title: qsTr("Rename the picture")
        acceptText: qsTr("Rename")
        acceptEnabled: field.text.trim() !== ""
        onAboutToShow: field.forceActiveFocus()
        onAccepted: root.renamed(still, field.text.trim())
        Field {
            id: field
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.margins: Theme.space4
            name: qsTr("Name of the picture")
            onAccepted: if (naming.acceptEnabled) naming.accept()
        }
    }
}
