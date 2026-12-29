import QtQuick

// The phone's tool panel: it takes the bottom of the editor, under the timeline, so the player and
// the clip being edited stay on screen (the panel is not a modal sheet). A title row with a
// confirm button closes it. The host sets `panelHeight`; the body is the default property.
// Properties: title, opened, panelHeight, safeBottom; read-only contentItem (the body).
// Signals: dismissed(). Methods: open(), close().
Item {
    id: root
    property string title: ""
    property bool opened: false
    property real panelHeight: 320
    default property alias body: bodyArea.data
    readonly property Item contentItem: bodyArea
    readonly property real safeBottom: SafeArea.margins.bottom
    signal dismissed

    function open() { opened = true }
    function close() {
        if (!opened)
            return
        opened = false
        dismissed()
    }

    height: opened ? panelHeight + safeBottom : 0
    visible: height > 0
    clip: true
    Behavior on height { NumberAnimation { duration: Theme.durationMed; easing.type: Theme.easing } }
    Accessible.role: Accessible.Pane
    Accessible.name: title

    Rectangle {
        id: sheet
        width: parent.width
        height: root.panelHeight + root.safeBottom + Theme.radiusSheet
        radius: Theme.radiusSheet
        color: Theme.overlay
        border.width: Theme.borderWidth
        border.color: Theme.border
    }
    Item {
        id: header
        width: parent.width
        height: Theme.controlHeight + Theme.space2
        Txt {
            anchors.left: parent.left
            anchors.leftMargin: Theme.space4
            anchors.right: done.left
            anchors.verticalCenter: parent.verticalCenter
            text: root.title
            font.pixelSize: Theme.fontSizeTitle
            font.weight: Font.DemiBold
            Accessible.role: Accessible.Heading
        }
        IconBtn {
            id: done
            anchors.right: parent.right
            anchors.rightMargin: Theme.space2
            anchors.verticalCenter: parent.verticalCenter
            icon: "check"
            name: qsTr("Done")
            round: true
            iconColor: Theme.accent
            onActivated: root.close()
        }
    }
    Item {
        id: bodyArea
        anchors.top: header.bottom
        anchors.bottom: parent.bottom
        anchors.bottomMargin: root.safeBottom
        anchors.left: parent.left
        anchors.right: parent.right
        // with the inset of the content (SlotHost) this lines up with the title; at the right the body
        // reaches the edge, where tabs that go on are cut off
        anchors.leftMargin: Theme.space4 - Theme.pad
        clip: true
    }
}
