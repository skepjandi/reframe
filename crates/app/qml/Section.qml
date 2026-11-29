import QtQuick

// A collapsible group inside a panel (details: Transform, Speed, Adjust...). The header is a
// button that toggles `expanded`. Properties: title, expanded, showHeader (false hides the header,
// for a section shown on its own), body (default property).
// Signal: toggled(bool). The height animates over 160 ms (instant under reduced motion).
Item {
    id: root
    property string title: ""
    property bool expanded: true
    property bool showHeader: true
    default property alias body: content.data
    signal toggled(bool expanded)

    implicitWidth: 320
    readonly property real _headHeight: showHeader ? head.implicitHeight : 0
    // the body's own implicit height, not childrenRect: a hidden body does not count itself out
    readonly property real _bodyHeight: content.children.length > 0 && content.children[0].implicitHeight > 0
            ? content.children[0].implicitHeight : content.childrenRect.height
    implicitHeight: _headHeight + (expanded ? _bodyHeight + Theme.space3 : 0)
    height: implicitHeight
    clip: true
    Behavior on height { NumberAnimation { duration: Theme.durationMed; easing.type: Theme.easing } }

    Interactive {
        id: head
        visible: root.showHeader
        height: root.showHeader ? implicitHeight : 0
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
            font.weight: Font.Medium
            anchors.left: chev.right
            anchors.leftMargin: Theme.space2
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
        }
    }
    Item {
        id: content
        visible: root.expanded
        anchors.top: head.bottom
        anchors.topMargin: Theme.space1
        width: parent.width
    }
}
