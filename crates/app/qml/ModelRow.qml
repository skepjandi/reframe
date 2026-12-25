import QtQuick
import QtQuick.Layouts

// One row of the model manager (on-device AI models: captions, cutout, denoise). Models are
// downloaded only after the user confirms; nothing here touches the network, the host does.
// Properties: title, detail (size, licence), status ("available" | "downloading" | "installed" |
//   "error"), progress (0..1 while downloading), message (error text).
// Signals: installRequested(), cancelRequested(), removeRequested(), retryRequested().
Rectangle {
    id: root
    property string title: ""
    property string detail: ""
    property string status: "available"
    property real progress: 0
    property string message: ""
    signal installRequested
    signal cancelRequested
    signal removeRequested
    signal retryRequested

    implicitHeight: Math.max(Theme.controlHeight + Theme.space4, content.implicitHeight + Theme.space4)
    implicitWidth: 360
    radius: Theme.radiusSmall
    color: Theme.raised
    border.width: Theme.borderWidth
    border.color: Theme.border
    Accessible.role: Accessible.ListItem
    Accessible.name: title + ", " + (status === "installed" ? qsTr("installed") : status === "downloading"
            ? qsTr("downloading %1 percent").arg(Math.round(progress * 100)) : (status === "error" ? qsTr("failed") : qsTr("not installed")))
    Accessible.description: detail

    RowLayout {
        id: content
        anchors.fill: parent
        anchors.margins: Theme.space2
        spacing: Theme.space3
        Icon {
            name: root.status === "installed" ? "circle-check" : (root.status === "error" ? "circle-exclamation-point" : "brain")
            color: root.status === "installed" ? Theme.success : (root.status === "error" ? Theme.danger : Theme.muted)
            Layout.alignment: Qt.AlignVCenter
        }
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 2
            Txt {
                text: root.title
                font.weight: Font.Medium
                Layout.fillWidth: true
                Accessible.ignored: true
            }
            Txt {
                visible: root.status !== "downloading"
                text: root.status === "error" && root.message !== "" ? Format.told(root.message) : root.detail
                small: true
                muted: root.status !== "error"
                color: root.status === "error" ? Theme.danger : Theme.muted
                Layout.fillWidth: true
                Accessible.ignored: true
            }
            Progress {
                visible: root.status === "downloading"
                value: root.progress
                Layout.fillWidth: true
                cancellable: false
                label: root.detail
            }
        }
        Btn {
            visible: root.status === "available"
            text: qsTr("Install")
            icon: "download"
            onActivated: root.installRequested()
        }
        Btn {
            visible: root.status === "downloading"
            text: qsTr("Cancel")
            variant: "ghost"
            onActivated: root.cancelRequested()
        }
        Btn {
            visible: root.status === "error"
            text: qsTr("Retry")
            onActivated: root.retryRequested()
        }
        IconBtn {
            visible: root.status === "installed"
            icon: "trash"
            name: qsTr("Remove %1").arg(root.title)
            onActivated: root.removeRequested()
        }
    }
}
