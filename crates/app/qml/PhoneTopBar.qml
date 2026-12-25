import QtQuick

// The phone's top bar: back to the projects, the project name (tap to rename) over its canvas
// summary, the overflow menu and the one primary Export action. It grows by the top safe area.
// Properties: projectName, summary, canExport. Signals: backRequested(), renameRequested(),
// moreRequested(), exportRequested().
Item {
    id: root
    property string projectName: ""
    property string summary: ""
    property bool canExport: false
    property bool chatting: false
    signal chatToggled(bool on)
    readonly property real safeTop: SafeArea.margins.top
    signal backRequested
    signal renameRequested
    signal moreRequested
    signal exportRequested

    implicitHeight: Theme.controlHeight + Theme.space2 * 2 + safeTop
    Accessible.role: Accessible.ToolBar
    Accessible.name: qsTr("Project")

    Item {
        anchors.fill: parent
        anchors.topMargin: root.safeTop
        anchors.leftMargin: Theme.space1
        anchors.rightMargin: Theme.space3
        IconBtn {
            id: back
            anchors.left: parent.left
            anchors.verticalCenter: parent.verticalCenter
            icon: "chevron-left"
            name: qsTr("Back to projects")
            onActivated: root.backRequested()
        }
        Interactive {
            id: title
            anchors.left: back.right
            anchors.right: chat.left
            anchors.verticalCenter: parent.verticalCenter
            height: Theme.controlHeight
            name: qsTr("Rename project")
            tip: ""
            Accessible.role: Accessible.Button
            Accessible.description: root.projectName
            onActivated: root.renameRequested()
            Rectangle {
                anchors.fill: parent
                radius: Theme.radiusSmall
                color: title.stateLayer
            }
            Column {
                anchors.left: parent.left
                anchors.leftMargin: Theme.space2
                anchors.right: parent.right
                anchors.rightMargin: Theme.space2
                anchors.verticalCenter: parent.verticalCenter
                Txt {
                    width: parent.width
                    text: root.projectName
                    font.pixelSize: Theme.fontSizeTitle
                    font.weight: Font.DemiBold
                    Accessible.ignored: true
                }
                Txt {
                    visible: root.summary !== ""
                    width: parent.width
                    text: root.summary
                    muted: true
                    small: true
                    Accessible.ignored: true
                }
            }
        }
        IconBtn {
            id: chat
            anchors.right: more.left
            anchors.verticalCenter: parent.verticalCenter
            icon: "bot"
            name: qsTr("Chat")
            checkable: true
            follows: root.chatting
            onToggled: on => root.chatToggled(on)
        }
        IconBtn {
            id: more
            anchors.right: exportBtn.left
            anchors.rightMargin: Theme.space1
            anchors.verticalCenter: parent.verticalCenter
            icon: "ellipsis"
            name: qsTr("More actions")
            onActivated: root.moreRequested()
        }
        Btn {
            id: exportBtn
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            text: qsTr("Export")
            icon: "upload"
            variant: "primary"
            enabled: root.canExport
            onActivated: root.exportRequested()
        }
    }
}
