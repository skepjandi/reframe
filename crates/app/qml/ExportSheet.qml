import QtQuick

// The phone's and tablet's export sheet: the export form, then the running job (progress, cancel) and
// its outcome. The file goes to `destination` (shown to the user), so no file dialog is needed.
// Properties: status ({state, fraction, output, error}), form (the ExportForm),
//   the form's inputs under their own names, destination. Signals: startRequested(options, extension), cancelRequested().
BottomSheet {
    id: root
    property var status: ({ state: "idle", fraction: 0, output: "", error: "" })
    property alias presets: form.presets
    property alias resolutions: form.resolutions
    property alias canvasWidth: form.canvasWidth
    property alias canvasHeight: form.canvasHeight
    property alias canvasFps: form.canvasFps
    property alias playheadTicks: form.playheadTicks
    property alias ranges: form.ranges
    property alias credits: form.credits
    property alias hdrProject: form.hdrProject
    property alias available: form.available
    property alias form: form
    property string destination: ""
    signal startRequested(var options, string extension)
    signal cancelRequested

    readonly property string exportState: status.state
    readonly property bool running: exportState === "running"
    // a job ended while this sheet was open or closed and the user has not seen the outcome yet
    property bool resultPending: false
    readonly property bool showFinished: exportState === "finished" && resultPending
    readonly property bool showForm: !running && !showFinished

    title: running ? qsTr("Exporting") : (showFinished ? qsTr("Export complete") : qsTr("Export"))
    autoHeight: true
    onExportStateChanged: if (exportState === "finished" || exportState === "failed" || exportState === "cancelled") resultPending = true
    onClosed: resultPending = false

    Column {
        id: content
        width: parent.width
        spacing: Theme.space3
        topPadding: Theme.space1

        // ---- choose
        Column {
            visible: root.showForm
            x: Theme.space4
            width: parent.width - 2 * Theme.space4
            spacing: Theme.space3
            ExportForm {
                id: form
                width: parent.width
                phoneSheet: true
            }
            Row {
                spacing: Theme.space2
                Icon { name: "hard-drive"; size: Theme.iconSizeSmall; color: Theme.muted; anchors.verticalCenter: parent.verticalCenter }
                Txt {
                    width: content.width - 2 * Theme.space4 - Theme.iconSizeSmall - Theme.space2
                    text: root.destination
                    muted: true
                    small: true
                    anchors.verticalCenter: parent.verticalCenter
                }
            }
            Txt {
                visible: root.resultPending && (root.exportState === "failed" || root.exportState === "cancelled")
                width: parent.width
                text: root.exportState === "failed" ? qsTr("The export failed: %1").arg(root.status.error ? Format.told(root.status.error) : qsTr("unknown error")) : qsTr("The export was cancelled.")
                color: root.exportState === "failed" ? Theme.danger : Theme.muted
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
            }
        }

        // ---- running
        Column {
            visible: root.exportState === "running"
            width: parent.width
            spacing: Theme.space3
            ProgressRing {
                anchors.horizontalCenter: parent.horizontalCenter
                size: Theme.rowTall + Theme.space6
                value: root.status.fraction
            }
            Txt {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                text: qsTr("Rendering. Keep reframe open until it finishes.")
                muted: true
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
                leftPadding: Theme.space4
                rightPadding: Theme.space4
            }
            Btn {
                x: Theme.space4
                width: parent.width - 2 * Theme.space4
                implicitHeight: Theme.rowTall
                text: qsTr("Cancel export")
                variant: "destructive"
                onActivated: root.cancelRequested()
            }
        }

        // ---- finished
        Column {
            visible: root.showFinished
            width: parent.width
            spacing: Theme.space3
            Icon {
                anchors.horizontalCenter: parent.horizontalCenter
                name: "circle-check"
                size: Theme.rowTall
                color: Theme.success
            }
            Txt {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                text: qsTr("Saved to %1").arg(root.status.output || root.destination)
                muted: true
                wrapMode: Text.WrapAnywhere
                elide: Text.ElideNone
                leftPadding: Theme.space4
                rightPadding: Theme.space4
            }
            Btn {
                x: Theme.space4
                width: parent.width - 2 * Theme.space4
                implicitHeight: Theme.rowTall
                text: qsTr("Done")
                variant: "primary"
                onActivated: root.close()
            }
        }
    }
    footer: Item {
        width: parent.width
        height: root.showForm ? Theme.rowTall + Theme.space2 : 0
        Btn {
            visible: root.showForm
            x: Theme.space4
            y: Theme.space1
            width: parent.width - 2 * Theme.space4
            implicitHeight: Theme.rowTall
            text: root.resultPending && (root.exportState === "failed" || root.exportState === "cancelled") ? qsTr("Try again") : qsTr("Export")
            icon: "upload"
            variant: "primary"
            onActivated: root.startRequested(form.options(), form.extension)
        }
    }
}
