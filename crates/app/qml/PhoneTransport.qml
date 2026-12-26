import QtQuick

// The phone's transport row under the player: the playhead time over the total at the left, one
// large play button in the middle, undo and redo at the right.
// Properties: position, duration (ticks), fpsNum, fpsDen, playing, canUndo, canRedo.
// Signals: playToggled(bool), undoRequested(), redoRequested().
Item {
    id: root
    property real position: 0
    property real duration: 0
    property int fpsNum: 30
    property int fpsDen: 1
    property bool playing: false
    property bool canUndo: false
    property bool canRedo: false
    signal playToggled(bool playing)
    signal undoRequested
    signal redoRequested

    implicitHeight: Theme.controlHeight + Theme.space3
    Accessible.role: Accessible.ToolBar
    Accessible.name: qsTr("Playback")

    Column {
        anchors.left: parent.left
        anchors.leftMargin: Theme.space4
        anchors.verticalCenter: parent.verticalCenter
        Timecode {
            ticks: root.position
            fpsNum: root.fpsNum
            fpsDen: root.fpsDen
            font.pixelSize: Theme.fontSizeMono
            font.weight: Font.Medium
        }
        Txt {
            text: Format.timecode(root.duration, root.fpsNum, root.fpsDen)
            mono: true
            muted: true
            small: true
            Accessible.name: qsTr("Duration %1").arg(text)
        }
    }
    IconBtn {
        anchors.centerIn: parent
        icon: root.playing ? "pause" : "play"
        name: root.playing ? qsTr("Pause") : qsTr("Play")
        round: true
        filled: true
        size: Theme.controlHeight
        enabled: root.duration > 0
        onActivated: root.playToggled(!root.playing)
    }
    Row {
        anchors.right: parent.right
        anchors.rightMargin: Theme.space2
        anchors.verticalCenter: parent.verticalCenter
        IconBtn { icon: "undo-2"; name: qsTr("Undo"); enabled: root.canUndo; onActivated: root.undoRequested() }
        IconBtn { icon: "redo-2"; name: qsTr("Redo"); enabled: root.canRedo; onActivated: root.redoRequested() }
    }
}
