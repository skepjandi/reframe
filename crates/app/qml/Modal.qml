import QtQuick
import QtQuick.Controls

// A modal dialog centered in the window. Content goes in the body (default property).
// Properties: title, acceptText, rejectText ("" hides it), destructive (accept button turns
// destructive), acceptEnabled. Signals: accepted(), rejected(). accept() acts as the accept button. Esc or the scrim reject; Enter
// accepts when focus is not in a text field. Focus is trapped while open and restored after.
// On a phone the dialog is a sheet docked to the bottom edge with equal-width buttons.
Popup {
    id: root
    property string title: ""
    property string acceptText: qsTr("OK")
    property string rejectText: qsTr("Cancel")
    property bool destructive: false
    property bool acceptEnabled: true
    default property alias body: bodyArea.data
    signal accepted
    signal rejected

    readonly property bool docked: Theme.phone
    readonly property real safeBottom: Overlay.overlay ? Overlay.overlay.SafeArea.margins.bottom : 0
    parent: Overlay.overlay
    anchors.centerIn: docked ? undefined : Overlay.overlay
    x: docked ? 0 : Math.round(((Overlay.overlay ? Overlay.overlay.width : 0) - width) / 2)
    y: docked ? (Overlay.overlay ? Math.max(0, Overlay.overlay.height - LayoutClass.keyboardHeight - height) : 0) : Math.round(((Overlay.overlay ? Overlay.overlay.height : 0) - height) / 2)
    modal: true
    focus: true
    padding: 0
    margins: 0
    width: docked ? (Overlay.overlay ? Overlay.overlay.width : 0) : Math.min(440, Overlay.overlay.width - 2 * Theme.space4)
    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside
    onClosed: if (!_decided) rejected()
    property bool _decided: false
    // the same outcome as pressing the accept button
    function accept() {
        _decided = true
        close()
        accepted()
    }
    onAboutToShow: _decided = false
    onOpenedChanged: Covered.change(root, opened)
    Component.onDestruction: Covered.change(root, false)

    readonly property Transition _fade: Transition { NumberAnimation { property: "opacity"; from: 0; to: 1; duration: Theme.durationMed } }
    readonly property Transition _rise: Transition {
        NumberAnimation { property: "y"; from: root.parent ? root.parent.height : 0
                          duration: Theme.durationMed; easing.type: Theme.easing }
    }
    enter: docked ? _rise : _fade
    exit: null
    Overlay.modal: Rectangle { color: Theme.scrim }
    background: Rectangle {
        color: Theme.overlay
        radius: root.docked ? Theme.radiusSheet : Theme.radius
        border.width: Theme.borderWidth
        border.color: Theme.border
        // the controls in front grab passively; without this a tap on them reaches the window behind
        TapHandler { gesturePolicy: TapHandler.ReleaseWithinBounds }
        Rectangle {  // square the bottom corners of the docked sheet
            visible: root.docked
            anchors.bottom: parent.bottom
            width: parent.width
            height: parent.radius
            color: parent.color
        }
    }
    contentItem: FocusScope {
        focus: true
        Accessible.role: Accessible.Dialog
        Accessible.name: root.title
        implicitHeight: col.implicitHeight
        Keys.onPressed: event => {
            if ((event.key === Qt.Key_Return || event.key === Qt.Key_Enter) && root.acceptEnabled) {
                root._decided = true
                root.close()
                root.accepted()
                event.accepted = true
            }
        }
        Column {
            id: col
            width: parent.width
            Txt {
                text: root.title
                font.pixelSize: Theme.fontSizeTitle
                font.weight: Font.DemiBold
                width: parent.width
                height: Theme.controlHeight + Theme.space3
                leftPadding: Theme.space4
                rightPadding: Theme.space4
                topPadding: Theme.space2
                Accessible.role: Accessible.Heading
                Accessible.name: text
            }
            Flickable {  // a body taller than the window scrolls between the title and the buttons
                id: scroll
                width: parent.width
                height: Math.min(contentHeight, (Overlay.overlay ? Overlay.overlay.height : contentHeight)
                                 - 2 * Theme.controlHeight - 5 * Theme.space4 - root.safeBottom)
                contentHeight: bodyArea.height
                clip: interactive
                interactive: contentHeight > height
                boundsBehavior: Flickable.StopAtBounds
                ScrollBar.vertical: ThemedScrollBar { visible: scroll.interactive }
                Item {
                    id: bodyArea
                    width: scroll.width
                    height: childrenRect.height + Theme.space2
                    // children manage their own horizontal margins through anchors.margins
                }
            }
            Row {
                layoutDirection: root.docked ? Qt.LeftToRight : Qt.RightToLeft
                spacing: Theme.gap
                width: parent.width
                height: Theme.controlHeight + Theme.space4 * 2 + (root.docked ? root.safeBottom : 0)
                leftPadding: Theme.space4
                rightPadding: Theme.space4
                topPadding: Theme.space4
                readonly property real buttonWidth: root.docked
                        ? (width - leftPadding - rightPadding - (root.rejectText !== "" ? spacing : 0)) / (root.rejectText !== "" ? 2 : 1)
                        : -1
                Btn {
                    visible: root.docked && root.rejectText !== ""
                    width: parent.buttonWidth
                    text: root.rejectText
                    onActivated: {
                        root._decided = true
                        root.close()
                        root.rejected()
                    }
                }
                Btn {
                    width: parent.buttonWidth > 0 ? parent.buttonWidth : implicitWidth
                    text: root.acceptText
                    variant: root.destructive ? "destructive" : "primary"
                    enabled: root.acceptEnabled
                    onActivated: {
                        root._decided = true
                        root.close()
                        root.accepted()
                    }
                }
                Btn {
                    visible: !root.docked && root.rejectText !== ""
                    text: root.rejectText
                    onActivated: {
                        root._decided = true
                        root.close()
                        root.rejected()
                    }
                }
            }
        }
    }
}
