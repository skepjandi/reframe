import QtQuick

// What the check of the edit found: mistakes with their place on the timeline, and a few numbers.
// Properties: check (the published JSON), revision (of the open project), fpsNum, fpsDen.
// Signals: startRequested(), placePicked(finding).
Modal {
    id: root
    property var check: ({ state: "idle" })
    property real revision: 0
    property int fpsNum: 30
    property int fpsDen: 1
    readonly property var report: check.report || null
    readonly property var icons: ({ error: "circle-x", warning: "circle-exclamation-point", note: "info" })
    signal startRequested
    signal placePicked(var finding)

    // The report is about the layers of a still, which has no times.
    readonly property bool design: report !== null && report.still !== null && report.still !== undefined

    title: design ? qsTr("Check the design") : qsTr("Check the edit")
    acceptText: qsTr("Done")
    rejectText: ""

    function numbers() {
        var n = report.numbers
        var out = [(n.cuts === 1 ? qsTr("1 cut, %1 a minute") : qsTr("%n cuts, %1 a minute", "", n.cuts)).arg(Math.round(n.cuts_per_minute))]
        if (n.longest_hold !== null)
            out.push(qsTr("the longest time without a cut is %1").arg(Format.duration(n.longest_hold)))
        if (n.first_words !== null)
            out.push(qsTr("the first words come at %1").arg(Format.duration(n.first_words)))
        if (n.silence !== null)
            out.push(qsTr("%1% is silent").arg(Math.round(n.silence * 100)))
        return out.join(", ") + "."
    }

    Column {
        x: Theme.space4
        width: parent.width - 2 * Theme.space4
        spacing: Theme.space3

        Progress {
            visible: root.check.state === "running"
            width: parent.width
            label: qsTr("Looking and listening")
            indeterminate: true
        }
        Txt {
            visible: root.check.state === "failed"
            width: parent.width
            text: qsTr("The check stopped: %1.").arg(Format.told(root.check.error))
            color: Theme.danger
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Txt {
            visible: root.report !== null
            width: parent.width
            text: root.report === null ? "" : root.report.findings.length > 0 ? qsTr("Pick one to go there.")
                  : root.design ? qsTr("No mistakes that can be measured. Whether the design is good is for you to see.")
                  : qsTr("No mistakes that can be measured. Whether the video is good is for you to see.")
            muted: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Repeater {
            model: root.report !== null ? root.report.findings : []
            Interactive {
                id: row
                required property var modelData
                width: parent.width
                implicitHeight: words.implicitHeight + 2 * Theme.space2
                name: root.design ? modelData.severity + ": " + Format.told(modelData.message) : qsTr("%1 at %2: %3").arg(modelData.severity).arg(Format.timecode(modelData.from, root.fpsNum, root.fpsDen)).arg(Format.told(modelData.message))
                Accessible.role: Accessible.Button
                Accessible.name: name
                onActivated: root.placePicked(modelData)
                Rectangle {
                    anchors.fill: parent
                    radius: Theme.radiusSmall
                    color: row.stateLayer
                }
                Icon {
                    id: mark
                    y: Theme.space2
                    size: Theme.iconSizeSmall
                    name: root.icons[row.modelData.severity]
                    color: row.modelData.severity === "error" ? Theme.danger : (row.modelData.severity === "warning" ? Theme.text : Theme.muted)
                }
                Column {
                    id: words
                    x: mark.width + Theme.space2
                    y: Theme.space2
                    width: parent.width - x
                    Txt {
                        width: parent.width
                        text: (root.design ? "" : Format.timecode(row.modelData.from, root.fpsNum, root.fpsDen) + "  ") + Format.told(row.modelData.message)
                        textFormat: Text.PlainText
                        wrapMode: Text.WordWrap
                        elide: Text.ElideNone
                    }
                    Txt {
                        width: parent.width
                        text: qsTr("Try: %1.").arg(row.modelData.fix)
                        muted: true
                        small: true
                        wrapMode: Text.WordWrap
                        elide: Text.ElideNone
                    }
                }
            }
        }
        Txt {
            visible: root.report !== null
            width: parent.width
            text: root.report === null ? "" : (root.design ? "" : root.numbers())
                  + (root.report.left_out > 0 ? " " + qsTr("%n more findings of the same kinds are not listed.", "", root.report.left_out) : "")
                  + (root.report.unchecked.length > 0 ? " " + qsTr("Not checked: %1.").arg(root.report.unchecked.map(Format.told).join("; ")) : "")
            textFormat: Text.PlainText
            muted: true
            small: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Btn {
            visible: root.check.state !== "running"
            text: root.report !== null && root.report.revision !== root.revision ? qsTr("The project changed. Check again") : qsTr("Check again")
            icon: "list-checks"
            onActivated: root.startRequested()
        }
    }
}
