import QtQuick
import QtQuick.Controls

// A sheet that rises from the bottom edge (phone: new project, export). Properties:
// title, heightFraction (of the window, default 0.6), autoHeight (fit the body and footer, at most
// 90% of the window), body (default property) and footer (fixed above the safe area). Signal: dismissed().
// Dragging the grip down more than a quarter of the sheet, Esc, or the scrim closes it; the slide
// is 160 ms ease-out and instant under reduced motion.
Popup {
    id: root
    property string title: ""
    property real heightFraction: 0.6
    property bool autoHeight: false
    property alias footer: footerArea.data
    readonly property real safeBottom: Overlay.overlay ? Overlay.overlay.SafeArea.margins.bottom : 0
    // the body's own implicit height (not its children's extent, which follows the sheet's height)
    readonly property real _bodyHeight: bodyArea.children.length > 0 ? bodyArea.children[0].implicitHeight : 0
    readonly property real _footerHeight: footerArea.height
    default property alias body: bodyArea.data
    signal dismissed

    parent: Overlay.overlay
    x: 0
    width: Overlay.overlay ? Overlay.overlay.width : 0
    height: !Overlay.overlay ? 0
            : (autoHeight ? Math.min(Math.round(Overlay.overlay.height * 0.9),
                                     header.height + _bodyHeight + _footerHeight + safeBottom + Theme.space3)
                          : Math.round(Overlay.overlay.height * heightFraction))
    y: Overlay.overlay ? Math.max(0, Overlay.overlay.height - LayoutClass.keyboardHeight - height) : 0
    modal: true
    focus: true
    padding: 0
    margins: 0
    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside
    onClosed: dismissed()
    onOpenedChanged: Covered.change(root, opened)
    Component.onDestruction: Covered.change(root, false)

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
        radius: Theme.radiusSheet
        border.width: Theme.borderWidth
        border.color: Theme.border
        // the controls in front grab passively; without this a tap on them reaches the window behind
        TapHandler { gesturePolicy: TapHandler.ReleaseWithinBounds }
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
                width: parent.width - 2 * Theme.space4 - Theme.controlHeight
                Accessible.role: Accessible.Heading
            }
            IconBtn {
                visible: root.title !== ""
                icon: "x"
                name: qsTr("Close %1").arg(root.title)
                round: true
                x: parent.width - width - Theme.space2
                y: Theme.sheetHandleHeight
                onActivated: root.close()
            }
            DragHandler {
                id: drag
                target: null
                yAxis.enabled: true
                xAxis.enabled: false
                onActiveChanged: if (!active && activeTranslation.y > root.height / 4) root.close()
            }
        }
        Flickable {  // a body taller than the sheet scrolls; the footer stays fixed
            id: scroll
            anchors.top: header.bottom
            anchors.bottom: footerArea.top
            width: parent.width
            clip: true
            contentHeight: root.autoHeight ? Math.max(height, root._bodyHeight) : height
            interactive: contentHeight > height
            boundsBehavior: Flickable.StopAtBounds
            ScrollBar.vertical: ThemedScrollBar { visible: scroll.interactive }
            Item {
                id: bodyArea
                width: scroll.width
                height: scroll.contentHeight
            }
        }
        Item {
            id: footerArea
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            anchors.bottomMargin: root.safeBottom
            height: childrenRect.height
        }
    }
}
