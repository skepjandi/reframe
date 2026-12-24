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

    title: "Check the edit"
    acceptText: "Done"
    rejectText: ""

    function numbers() {
        var n = report.numbers
        var out = [n.cuts + (n.cuts === 1 ? " cut" : " cuts") + ", " + Math.round(n.cuts_per_minute) + " a minute"]
        if (n.longest_hold !== null)
            out.push("the longest time without a cut is " + Format.duration(n.longest_hold))
        if (n.first_words !== null)
            out.push("the first words come at " + Format.duration(n.first_words))
        if (n.silence !== null)
            out.push(Math.round(n.silence * 100) + "% is silent")
        return out.join(", ") + "."
    }

    Column {
        x: Theme.space4
        width: parent.width - 2 * Theme.space4
        spacing: Theme.space3

        Progress {
            visible: root.check.state === "running"
            width: parent.width
            label: "Looking and listening"
            indeterminate: true
        }
        Txt {
            visible: root.check.state === "failed"
            width: parent.width
            text: "The check stopped: " + (root.check.error || "") + "."
            color: Theme.danger
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Txt {
            visible: root.report !== null
            width: parent.width
            text: root.report === null ? "" : root.report.findings.length > 0 ? "Pick one to go there."
                  : "No mistakes that can be measured. Whether the video is good is for you to see."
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
                name: modelData.severity + " at " + Format.timecode(modelData.from, root.fpsNum, root.fpsDen) + ": " + modelData.message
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
                        text: Format.timecode(row.modelData.from, root.fpsNum, root.fpsDen) + "  " + row.modelData.message
                        textFormat: Text.PlainText
                        wrapMode: Text.WordWrap
                        elide: Text.ElideNone
                    }
                    Txt {
                        width: parent.width
                        text: "Try: " + row.modelData.fix + "."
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
            text: root.report === null ? "" : root.numbers()
                  + (root.report.left_out > 0 ? " " + root.report.left_out + " more findings of the same kinds are not listed." : "")
                  + (root.report.unchecked.length > 0 ? " Not checked: " + root.report.unchecked.join("; ") + "." : "")
            textFormat: Text.PlainText
            muted: true
            small: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Btn {
            visible: root.check.state !== "running"
            text: root.report !== null && root.report.revision !== root.revision ? "The project changed. Check again" : "Check again"
            icon: "list-checks"
            onActivated: root.startRequested()
        }
    }
}
