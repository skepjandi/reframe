import QtQuick

// What to do with media another app shared with reframe. Nothing has been copied yet. Properties:
// count (files), projectName (the open project, "" for none). Signals: newProjectRequested(),
// addRequested().
BottomSheet {
    id: root
    property int count: 0
    property string projectName: ""
    signal newProjectRequested
    signal addRequested

    title: count === 1 ? qsTr("1 shared file") : qsTr("%1 shared files").arg(count)
    autoHeight: true

    Column {
        width: parent.width
        topPadding: Theme.space1
        bottomPadding: Theme.space3
        ActionRow {
            x: Theme.space2
            width: parent.width - 2 * Theme.space2
            icon: "plus"
            title: qsTr("Start a new project")
            subtitle: qsTr("Edit it yourself or ask the agent")
            onActivated: {
                root.close()
                root.newProjectRequested()
            }
        }
        ActionRow {
            visible: root.projectName !== ""
            x: Theme.space2
            width: parent.width - 2 * Theme.space2
            icon: "folder-open"
            title: qsTr("Add to the open project")
            subtitle: root.projectName
            onActivated: {
                root.close()
                root.addRequested()
            }
        }
    }
}
