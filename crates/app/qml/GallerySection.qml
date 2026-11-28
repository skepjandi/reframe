import QtQuick

// A titled block of the component gallery: a heading over a wrapping flow of examples.
// Properties: title, note (a line under the title). Children go in the flow.
Item {
    id: root
    objectName: "section"
    property string title: ""
    property string note: ""
    default property alias examples: flow.data
    width: parent ? parent.width : 400
    implicitHeight: head.height + flow.height + Theme.space6

    Column {
        id: head
        width: parent.width
        spacing: Theme.space1
        Txt {
            text: root.title
            font.pixelSize: Theme.fontSizeLarge
            font.weight: Font.DemiBold
            width: parent.width
            Accessible.role: Accessible.Heading
            Accessible.name: root.title
        }
        Txt {
            visible: root.note !== ""
            text: root.note
            muted: true
            width: parent.width
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Item { width: 1; height: Theme.space3 }
    }
    Flow {
        id: flow
        anchors.top: head.bottom
        width: parent.width
        spacing: Theme.space4
    }
}
