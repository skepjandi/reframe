import QtQuick

// The pictures that would leave the device, as they are sent. Properties: files (their paths),
// receiver (who gets them).
Flow {
    id: root
    property var files: []
    property string receiver: ""
    spacing: Theme.gap
    visible: files.length > 0
    Repeater {
        model: root.files
        Rectangle {
            id: frame
            required property string modelData
            required property int index
            readonly property real side: Math.min(root.width, Theme.hitMinTouch * 4)
            width: root.files.length === 1 ? root.width : Math.min(side, (root.width - root.spacing) / 2)
            height: Math.min(side, picture.implicitWidth > 0 ? width * picture.implicitHeight / picture.implicitWidth : side)
            color: Theme.field
            radius: Theme.radiusSmall
            border.width: Theme.borderWidth
            border.color: Theme.outline
            Accessible.role: Accessible.Graphic
            Accessible.name: qsTr("Picture %1 of %2 that goes to %3").arg(index + 1).arg(root.files.length).arg(root.receiver)
            Image {
                id: picture
                anchors.fill: parent
                anchors.margins: Theme.borderWidth
                source: frame.modelData !== "" ? Format.fileUrl(frame.modelData) : ""
                fillMode: Image.PreserveAspectFit
                asynchronous: true
                cache: false
            }
        }
    }
}
