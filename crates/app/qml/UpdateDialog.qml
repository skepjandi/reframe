import QtQuick

// The Updates dialog: what version runs, whether a newer release is published, and the one action
// that fits the moment (check, install, restart). `status` is the parsed JSON of the Updater
// object: {supported, auto_check, phase, current, latest, notes, downloaded, total, error} with
// phase one of idle, checking, up_to_date, available, downloading, ready, failed.
// Signals: checkRequested(), installRequested(), restartRequested(), autoCheckToggled(bool).
// Nothing is sent anywhere until the user checks or turns the start-up check on.
Modal {
    id: root
    property var status: ({ phase: "idle", current: "", latest: "", notes: "", downloaded: 0,
                            total: 0, error: "", auto_check: false })
    signal checkRequested
    signal installRequested
    signal restartRequested
    signal autoCheckToggled(bool on)

    readonly property string phase: status.phase
    readonly property string summary: {
        if (phase === "checking")
            return qsTr("Looking for a newer release\u2026")
        if (phase === "up_to_date")
            return qsTr("reframe %1 is the latest version.").arg(status.current)
        if (phase === "available")
            return qsTr("reframe %1 is available. You are running %2.").arg(status.latest).arg(status.current)
        if (phase === "downloading")
            return qsTr("Downloading reframe %1\u2026").arg(status.latest)
        if (phase === "ready")
            return qsTr("reframe %1 is installed. Restart to start using it.").arg(status.latest)
        if (phase === "failed")
            return qsTr("The update did not finish.")
        return qsTr("You are running reframe %1.").arg(status.current)
    }

    title: qsTr("Updates")
    acceptText: qsTr("Close")
    rejectText: ""

    Column {
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.margins: Theme.space4
        spacing: Theme.space3
        Txt {
            width: parent.width
            text: root.summary
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Txt {
            visible: root.phase === "available" && root.status.notes !== ""
            width: parent.width
            text: root.status.notes
            muted: true
            small: true
            wrapMode: Text.WordWrap
            maximumLineCount: 8
        }
        Txt {
            visible: root.status.error !== ""
            width: parent.width
            text: Format.told(root.status.error)
            color: Theme.danger
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Progress {
            visible: root.phase === "downloading"
            width: parent.width
            label: qsTr("Downloading")
            indeterminate: root.status.total <= 0
            value: root.status.total > 0 ? root.status.downloaded / root.status.total : 0
        }
        Btn {
            visible: root.phase === "available"
            width: parent.width
            text: qsTr("Install %1").arg(root.status.latest)
            icon: "download"
            variant: "primary"
            onActivated: root.installRequested()
        }
        Btn {
            visible: root.phase === "ready"
            width: parent.width
            text: qsTr("Restart now")
            icon: "refresh-cw"
            variant: "primary"
            onActivated: root.restartRequested()
        }
        Btn {
            visible: root.phase === "idle" || root.phase === "up_to_date" || root.phase === "failed"
            width: parent.width
            text: root.phase === "failed" ? qsTr("Try again") : qsTr("Check for updates")
            icon: "refresh-cw"
            onActivated: root.checkRequested()
        }
        Toggle {
            width: parent.width
            text: qsTr("Check for updates when reframe starts")
            follows: root.status.auto_check
            onToggled: on => root.autoCheckToggled(on)
        }
        Txt {
            width: parent.width
            text: qsTr("Checking reads the latest release from github.com/skepjandi/reframe. Nothing about you or your projects is sent.")
            muted: true
            small: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
    }
}
