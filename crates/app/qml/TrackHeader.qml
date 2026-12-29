import QtQuick

// The header at the left of a track: kind icon, name and the lane switches. Wide (desktop, tablet):
// name plus lock / mute-or-hide / solo buttons. Narrow (phone): one button that toggles the kind's
// main switch (hide for picture tracks, mute for audio); every switch is also in the context menu.
// Properties: kind, title, locked, muted, hidden, solo, compact. Signal: switched(string prop, bool value)
// with prop one of "locked" | "muted" | "hidden" | "solo"; reordered(step) (-1 up, 1 down) and
// removeRequested() from the menu (`canMoveUp`, `canMoveDown`; the main track stays).
Rectangle {
    id: root
    property string kind: "main"
    property string title: ""
    property bool locked: false
    property bool muted: false
    property bool hidden: false
    property bool solo: false
    property bool compact: width < 100
    readonly property bool isAudio: kind === "audio"
    readonly property string kindIcon: isAudio ? "audio-lines" : (kind === "overlay" ? "layers" : "video")
    property bool canMoveUp: false
    property bool canMoveDown: false
    signal switched(string prop, bool value)
    signal reordered(int step)
    signal removeRequested

    color: Theme.panel
    Accessible.role: Accessible.Pane
    Accessible.name: qsTr("%1 track").arg(title)

    Rectangle {
        anchors.right: parent.right
        width: Theme.borderWidth
        height: parent.height
        color: Theme.border
    }
    Rectangle {  // the track's colour key: color is never the only cue, the icon names the kind too
        width: 3
        height: parent.height - Theme.space2
        anchors.verticalCenter: parent.verticalCenter
        radius: Math.min(width, height) / 2
        color: root.isAudio ? Theme.clipAudio : (root.kind === "overlay" ? Theme.clipOverlay : Theme.clipVideo)
    }

    // wide layout
    Row {
        visible: !root.compact
        anchors.fill: parent
        anchors.leftMargin: Theme.space2
        anchors.rightMargin: Theme.space1
        spacing: Theme.space1
        Icon {
            name: root.kindIcon
            size: Theme.iconSizeSmall
            color: Theme.muted
            anchors.verticalCenter: parent.verticalCenter
        }
        Txt {
            width: Math.max(0, parent.width - 3 * switchSize - 4 * parent.spacing - Theme.iconSizeSmall)
            text: root.title
            small: true
            anchors.verticalCenter: parent.verticalCenter
            Accessible.ignored: true
        }
        IconBtn {
            icon: root.locked ? "lock" : "lock-open"
            name: root.locked ? qsTr("Unlock %1").arg(root.title) : qsTr("Lock %1").arg(root.title)
            size: root.switchSize
            checkable: true
            follows: root.locked
            anchors.verticalCenter: parent.verticalCenter
            onToggled: v => root.switched("locked", v)
        }
        IconBtn {
            icon: root.isAudio ? (root.muted ? "volume-x" : "volume-2") : (root.hidden ? "eye-off" : "eye")
            name: root.isAudio ? (root.muted ? qsTr("Unmute %1").arg(root.title) : qsTr("Mute %1").arg(root.title))
                               : (root.hidden ? qsTr("Show %1").arg(root.title) : qsTr("Hide %1").arg(root.title))
            size: root.switchSize
            checkable: true
            follows: root.isAudio ? root.muted : root.hidden
            anchors.verticalCenter: parent.verticalCenter
            onToggled: v => root.switched(root.isAudio ? "muted" : "hidden", v)
        }
        IconBtn {
            visible: root.isAudio
            icon: "headphones"
            name: root.solo ? qsTr("Unsolo %1").arg(root.title) : qsTr("Solo %1").arg(root.title)
            size: root.switchSize
            checkable: true
            follows: root.solo
            anchors.verticalCenter: parent.verticalCenter
            onToggled: v => root.switched("solo", v)
        }
    }
    readonly property real switchSize: Theme.touch ? Theme.hitMinTouch : Theme.controlCompact

    // compact layout
    IconBtn {
        visible: root.compact
        anchors.centerIn: parent
        icon: root.isAudio ? (root.muted ? "volume-x" : root.kindIcon) : (root.hidden ? "eye-off" : root.kindIcon)
        name: root.isAudio ? (root.muted ? qsTr("Unmute %1").arg(root.title) : qsTr("Mute %1").arg(root.title))
                           : (root.hidden ? qsTr("Show %1").arg(root.title) : qsTr("Hide %1").arg(root.title))
        size: Theme.hitMinTouch
        checkable: true
        follows: root.isAudio ? root.muted : root.hidden
        onToggled: v => root.switched(root.isAudio ? "muted" : "hidden", v)
    }

    ContextMenu {
        target: root
        name: qsTr("%1 track menu").arg(root.title)
        model: [
            { label: root.locked ? qsTr("Unlock track") : qsTr("Lock track"), icon: root.locked ? "lock-open" : "lock" },
            { label: root.isAudio ? (root.muted ? qsTr("Unmute track") : qsTr("Mute track")) : (root.hidden ? qsTr("Show track") : qsTr("Hide track")),
              icon: root.isAudio ? "volume-x" : "eye-off" },
            { label: root.solo ? qsTr("Unsolo track") : qsTr("Solo track"), icon: "headphones", enabled: root.isAudio }
        ].concat(root.kind === "main" ? [] : [
            { separator: true },
            { label: qsTr("Move track up"), icon: "arrow-up", enabled: root.canMoveUp },
            { label: qsTr("Move track down"), icon: "arrow-down", enabled: root.canMoveDown },
            { label: qsTr("Remove track"), icon: "trash", danger: true, enabled: !root.locked }
        ])
        onTriggered: (i, entry) => {
            if (i === 0) root.switched("locked", !root.locked)
            else if (i === 1) root.switched(root.isAudio ? "muted" : "hidden", !(root.isAudio ? root.muted : root.hidden))
            else if (i === 2) root.switched("solo", !root.solo)
            else if (i === 4) root.reordered(-1)
            else if (i === 5) root.reordered(1)
            else root.removeRequested()
        }
    }
}
