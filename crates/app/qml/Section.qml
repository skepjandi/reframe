import QtQuick

// A collapsible group inside a panel (details: Transform, Speed, Adjust...). The header is a
// button that toggles `expanded`. Properties: title, expanded, body (default property).
// Signal: toggled(bool). The height animates over 160 ms (instant under reduced motion).
Item {
    id: root
    property string title: ""
    property bool expanded: true
    default property alias body: content.data
    signal toggled(bool expanded)

    implicitWidth: 320
    implicitHeight: head.height + (expanded ? content.childrenRect.height + Theme.space3 : 0)
    height: implicitHeight
    clip: true
    Behavior on height { NumberAnimation { duration: Theme.durationMed; easing.type: Theme.easing } }

    Interactive {
        id: head
        width: parent.width
        name: root.title
        tip: ""
        Accessible.checkable: true
        Accessible.checked: root.expanded
        onActivated: {
            root.expanded = !root.expanded
            root.toggled(root.expanded)
        }
        Rectangle {
            anchors.fill: parent
            color: head.stateLayer
            radius: Theme.radiusSmall
        }
        Icon {
            id: chev
            name: "chevron-right"
            size: Theme.iconSizeSmall
            color: Theme.muted
            rotation: root.expanded ? 90 : 0
            x: Theme.space2
            anchors.verticalCenter: parent.verticalCenter
            Behavior on rotation { NumberAnimation { duration: Theme.durationFast } }
        }
        Txt {
            text: root.title
            font.weight: Font.DemiBold
            anchors.left: chev.right
            anchors.leftMargin: Theme.space2
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
        }
    }
    Item {
        id: content
        visible: root.expanded || root.height > head.height
        anchors.top: head.bottom
        anchors.topMargin: Theme.space1
        width: parent.width
    }
}
