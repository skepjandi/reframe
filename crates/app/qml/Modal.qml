import QtQuick
import QtQuick.Controls

// A modal dialog centered in the window. Content goes in the body (default property).
// Properties: title, acceptText, rejectText ("" hides it), destructive (accept button turns
// destructive), acceptEnabled. Signals: accepted(), rejected(). Esc or the scrim reject; Enter
// accepts when focus is not in a text field. Focus is trapped while open and restored after.
Popup {
    id: root
    property string title: ""
    property string acceptText: "OK"
    property string rejectText: "Cancel"
    property bool destructive: false
    property bool acceptEnabled: true
    default property alias body: bodyArea.data
    signal accepted
    signal rejected

    parent: Overlay.overlay
    anchors.centerIn: Overlay.overlay
    modal: true
    focus: true
    padding: 0
    width: Math.min(Theme.phone ? Overlay.overlay.width - 2 * Theme.space4 : 440, Overlay.overlay.width - 2 * Theme.space4)
    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside
    onClosed: if (!_decided) rejected()
    property bool _decided: false
    onAboutToShow: _decided = false

    enter: Transition { NumberAnimation { property: "opacity"; from: 0; to: 1; duration: Theme.durationMed } }
    exit: null
    Overlay.modal: Rectangle { color: Theme.scrim }
    background: Rectangle {
        color: Theme.raised
        radius: Theme.radius
        border.width: Theme.borderWidth
        border.color: Theme.outline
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
            Item {
                id: bodyArea
                width: parent.width
                height: childrenRect.height + Theme.space2
                // children manage their own horizontal margins through anchors.margins
            }
            Row {
                layoutDirection: Qt.RightToLeft
                spacing: Theme.gap
                width: parent.width
                height: Theme.controlHeight + Theme.space4 * 2
                rightPadding: Theme.space4
                topPadding: Theme.space4
                Btn {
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
                    visible: root.rejectText !== ""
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
