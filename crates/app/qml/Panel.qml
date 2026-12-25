import QtQuick

// A titled surface: header (title, actions slot, optional collapse button) over a body.
// Properties: title, collapsible, collapsed, body (default property), actions (header slot).
// Signal: collapsedToggled(bool). The collapse button is a keyboard-reachable control.
Rectangle {
    id: root
    property string title: ""
    property bool collapsible: false
    property bool collapsed: false
    default property alias body: bodyArea.data
    property alias actions: actionRow.data
    readonly property int headerHeight: title !== "" || collapsible ? Theme.controlHeight + Theme.space1 : 0
    signal collapsedToggled(bool collapsed)

    color: Theme.panel
    radius: Theme.radius
    border.width: Theme.borderWidth
    border.color: Theme.border
    implicitHeight: headerHeight + (collapsed ? 0 : bodyArea.childrenRect.height)
    Accessible.role: Accessible.Pane
    Accessible.name: title

    Item {
        id: header
        visible: root.headerHeight > 0
        width: parent.width
        height: root.headerHeight
        Txt {
            text: root.title
            muted: true
            small: true
            font.weight: Font.Medium
            anchors.left: parent.left
            anchors.leftMargin: Theme.pad
            anchors.right: actionRow.left
            anchors.verticalCenter: parent.verticalCenter
        }
        Row {
            id: actionRow
            anchors.right: toggle.visible ? toggle.left : parent.right
            anchors.rightMargin: Theme.space1
            anchors.verticalCenter: parent.verticalCenter
            spacing: Theme.space1
        }
        IconBtn {
            id: toggle
            visible: root.collapsible
            icon: root.collapsed ? "chevron-down" : "chevron-up"
            name: (root.collapsed ? qsTr("Expand %1") : qsTr("Collapse %1")).arg(root.title)
            size: Theme.controlHeight
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            onActivated: {
                root.collapsed = !root.collapsed
                root.collapsedToggled(root.collapsed)
            }
        }
    }
    Item {
        id: bodyArea
        visible: !root.collapsed
        anchors.top: header.bottom
        anchors.bottom: parent.bottom
        anchors.left: parent.left
        anchors.right: parent.right
        clip: true
    }
}
