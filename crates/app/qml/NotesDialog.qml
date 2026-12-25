import QtQuick

// The notes on the picture, open ones first. Properties: pins (from the timeline snapshot), fpsNum,
// fpsDen, canAsk (an agent is set up). Signals: addRequested(), goRequested(pin),
// askRequested(pin), answered(pin, answer) with null to open it again, removeRequested(pin).
Modal {
    id: root
    property var pins: []
    property int fpsNum: 30
    property int fpsDen: 1
    property bool canAsk: false
    readonly property var ordered: pins.filter(function (p) { return p.answer === null })
                                       .concat(pins.filter(function (p) { return p.answer !== null }))
    signal addRequested
    signal goRequested(var pin)
    signal askRequested(var pin)
    signal answered(var pin, var answer)
    signal removeRequested(var pin)

    title: qsTr("Notes on the picture")
    acceptText: qsTr("Done")
    rejectText: ""

    Column {
        x: Theme.space4
        width: parent.width - 2 * Theme.space4
        spacing: Theme.space3

        Txt {
            width: parent.width
            text: root.pins.length === 0 ? qsTr("Point at something in the video and write what should change. You or an agent can work through the notes later. They are never in the export.")
                                         : qsTr("Agents read the open notes and say what they did.")
            muted: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Btn {
            text: qsTr("Add a note")
            icon: "pencil"
            onActivated: root.addRequested()
        }
        Repeater {
            model: root.ordered
            Column {
                id: entry
                required property var modelData
                readonly property bool open: modelData.answer === null
                readonly property string place: Format.timecode(modelData.from, root.fpsNum, root.fpsDen)
                width: parent.width
                spacing: Theme.space1
                Txt {
                    width: parent.width
                    text: entry.place + "  " + entry.modelData.text
                    textFormat: Text.PlainText
                    muted: !entry.open
                    wrapMode: Text.WordWrap
                    elide: Text.ElideNone
                }
                Txt {
                    visible: !entry.open || entry.modelData.lost
                    width: parent.width
                    text: !entry.open ? (entry.modelData.answer !== "" ? qsTr("Done: %1").arg(entry.modelData.answer) : qsTr("Done"))
                                      : qsTr("What it was about is not on the timeline any more.")
                    textFormat: Text.PlainText
                    muted: true
                    small: true
                    wrapMode: Text.WordWrap
                    elide: Text.ElideNone
                }
                Flow {
                    width: parent.width
                    spacing: Theme.space1
                    Btn { text: qsTr("Go there"); name: qsTr("Go to the note at %1").arg(entry.place); variant: "ghost"; onActivated: root.goRequested(entry.modelData) }
                    Btn {
                        visible: entry.open && root.canAsk
                        text: qsTr("Ask the agent")
                        name: qsTr("Ask the agent about the note at %1").arg(entry.place)
                        variant: "ghost"
                        onActivated: root.askRequested(entry.modelData)
                    }
                    Btn {
                        text: entry.open ? qsTr("Done") : qsTr("Open again")
                        name: (entry.open ? qsTr("Mark as done, the note at %1") : qsTr("Open again, the note at %1")).arg(entry.place)
                        variant: "ghost"
                        onActivated: root.answered(entry.modelData, entry.open ? "" : null)
                    }
                    IconBtn { icon: "trash"; name: qsTr("Delete the note at %1").arg(entry.place); onActivated: root.removeRequested(entry.modelData) }
                }
            }
        }
    }
}
