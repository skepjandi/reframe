import QtQuick

// A row of tabs. `model` is an array of {label, icon, badge}; `current` the selected index.
// `selection`, when set from the host's state (`selection: expr`), is the one source of truth: the
// control follows it, and snaps back to it when the host does not accept a pick. Binding `current`
// instead stops following the host after the first pick (the control assigns `current` itself).
// Signal: picked(int index). Left/Right move, Home/End jump; one tab stop. The selected tab has an
// accent underline and bright text (the label, not just the color, marks it).
FocusScope {
    id: root
    property var model: []
    property int current: 0
    property var selection: undefined
    property string name: qsTr("Tabs")
    property real endSpace: 0 // after the last tab on a phone, for a strip that runs to the edge of the screen
    signal picked(int index)

    function choose(i) {
        if (i < 0 || i >= model.length || i === current)
            return
        current = i
        picked(i)
        _follow()
    }
    function _follow() {
        if (selection !== undefined)
            current = selection
        Qt.callLater(_reveal)
    }
    function _reveal() {
        if (!Theme.phone || current < 0 || current >= model.length)
            return
        var tab = phoneTabs.itemAt(current)
        if (!tab || !(phoneStrip.width > 0)) // not laid out yet
            return
        if (tab.x < phoneStrip.contentX)
            phoneStrip.contentX = tab.x
        else if (tab.x + tab.width + endSpace > phoneStrip.contentX + phoneStrip.width)
            phoneStrip.contentX = tab.x + tab.width + endSpace - phoneStrip.width
    }
    onSelectionChanged: _follow()
    onCurrentChanged: Qt.callLater(_reveal)
    onModelChanged: Qt.callLater(_reveal)
    Component.onCompleted: _follow()

    readonly property real _tabHeight: Theme.controlHeight + 2
    implicitHeight: Theme.phone ? _tabHeight : Math.max(_tabHeight, desktopFlow.childrenRect.height + 1)
    implicitWidth: Theme.phone ? phoneRow.implicitWidth : desktopFlow.childrenRect.width
    height: implicitHeight
    activeFocusOnTab: true
    Accessible.role: Accessible.PageTabList
    Accessible.name: name
    Keys.onPressed: event => {
        if (event.key === Qt.Key_Right) choose(current + 1)
        else if (event.key === Qt.Key_Left) choose(current - 1)
        else if (event.key === Qt.Key_Home) choose(0)
        else if (event.key === Qt.Key_End) choose(model.length - 1)
        else return
        event.accepted = true
    }

    Rectangle {
        anchors.bottom: parent.bottom
        width: parent.width
        height: 1
        color: Theme.border
    }
    Component {
        id: tabDelegate
        Interactive {
            id: tab
            required property int index
            required property var modelData
            readonly property bool on: root.current === index
            height: root._tabHeight
            name: modelData.label
            selected: on
            activeFocusOnTab: false
            keyActivates: false
            implicitWidth: tabRow.implicitWidth + 2 * (Theme.phone ? Theme.space3 : Theme.space2)
            Accessible.role: Accessible.PageTab
            Accessible.checkable: true
            Accessible.checked: on
            onActivated: {
                root.forceActiveFocus()
                root.choose(index)
            }
            Rectangle {
                anchors.fill: parent
                anchors.bottomMargin: Theme.borderWidth
                radius: Theme.radiusSmall
                color: tab.on ? Theme.selectedFill : tab.stateLayer
            }
            Row {
                id: tabRow
                anchors.centerIn: parent
                spacing: Theme.space1 + 2
                Icon {
                    visible: !!tab.modelData.icon
                    name: tab.modelData.icon ? tab.modelData.icon : ""
                    size: Theme.iconSizeSmall + 2
                    color: tab.on ? Theme.accent : Theme.muted
                    anchors.verticalCenter: parent.verticalCenter
                }
                Txt {
                    text: tab.modelData.label
                    color: tab.on ? Theme.accent : Theme.muted
                    font.weight: tab.on ? Font.DemiBold : Font.Normal
                    anchors.verticalCenter: parent.verticalCenter
                }
                Badge {
                    visible: !!tab.modelData.badge
                    text: tab.modelData.badge ? String(tab.modelData.badge) : ""
                    tone: "accent"
                    anchors.verticalCenter: parent.verticalCenter
                }
            }
        }
    }
    Flow {
        id: desktopFlow
        visible: !Theme.phone
        width: root.width
        spacing: Theme.space1
        Repeater {
            model: Theme.phone ? [] : root.model
            delegate: tabDelegate
        }
    }
    Flickable {
        id: phoneStrip
        onWidthChanged: Qt.callLater(root._reveal)
        visible: Theme.phone
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        height: root._tabHeight
        clip: true
        interactive: contentWidth > width
        boundsBehavior: Flickable.StopAtBounds
        contentWidth: Math.max(width, phoneRow.implicitWidth + root.endSpace)
        contentHeight: height
        Row {
            id: phoneRow
            onImplicitWidthChanged: Qt.callLater(root._reveal)
            height: root._tabHeight
            spacing: Theme.space1
            Repeater {
                id: phoneTabs
                model: Theme.phone ? root.model : []
                delegate: tabDelegate
            }
        }
    }
    FocusRing { visible: root.activeFocus; inset: -1 }
}
