import QtQuick
import QtQuick.Controls

// A sheet that rises from the bottom edge (phone panels: media, details, export). Properties:
// title, heightFraction (of the window, default 0.6), body (default property). Signal: dismissed().
// Dragging the grip down more than a quarter of the sheet, Esc, or the scrim closes it; the slide
// is 160 ms ease-out and instant under reduced motion.
Popup {
    id: root
    property string title: ""
    property real heightFraction: 0.6
    default property alias body: bodyArea.data
    signal dismissed

    parent: Overlay.overlay
    x: 0
    width: Overlay.overlay ? Overlay.overlay.width : 0
    height: Overlay.overlay ? Math.round(Overlay.overlay.height * heightFraction) : 0
    y: Overlay.overlay ? Overlay.overlay.height - height : 0
    modal: true
    focus: true
    padding: 0
    margins: 0
    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside
    onClosed: dismissed()

    enter: Transition {
        NumberAnimation { property: "y"; from: root.parent ? root.parent.height : 0
                          duration: Theme.durationMed; easing.type: Theme.easing }
    }
    exit: Transition {
        NumberAnimation { property: "y"; to: root.parent ? root.parent.height : 0
                          duration: Theme.durationMed; easing.type: Theme.easing }
    }
    Overlay.modal: Rectangle { color: Theme.scrim }
    background: Rectangle {
        color: Theme.overlay
        radius: Theme.radius
        border.width: Theme.borderWidth
        border.color: Theme.border
        Rectangle {  // square the bottom corners
            anchors.bottom: parent.bottom
            width: parent.width
            height: parent.radius
            color: parent.color
        }
    }
    contentItem: Item {
        Accessible.role: Accessible.Dialog
        Accessible.name: root.title
        Item {  // grip + title
            id: header
            width: parent.width
            height: Theme.sheetHandleHeight + (root.title !== "" ? Theme.controlHeight : 0)
            Rectangle {
                width: Theme.controlProminent
                height: 4
                radius: Math.min(width, height) / 2
                color: Theme.outline
                anchors.horizontalCenter: parent.horizontalCenter
                y: Theme.space2
            }
            Txt {
                visible: root.title !== ""
                text: root.title
                font.weight: Font.DemiBold
                font.pixelSize: Theme.fontSizeTitle
                x: Theme.space4
                y: Theme.sheetHandleHeight
                height: Theme.controlHeight
                width: parent.width - 2 * Theme.space4
            }
            DragHandler {
                id: drag
                target: null
                yAxis.enabled: true
                xAxis.enabled: false
                onActiveChanged: if (!active && activeTranslation.y > root.height / 4) root.close()
            }
        }
        Item {
            id: bodyArea
            anchors.top: header.bottom
            anchors.bottom: parent.bottom
            width: parent.width
            clip: true
        }
    }
}
