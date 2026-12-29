import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// Caption tracks are manually entered/imported only; this panel never translates text. Rows are kept
// by position, so an edit's new snapshot updates the open row instead of replacing it.
ColumnLayout {
    id: root
    property var formats: []
    property string format: "srt"
    property var cues: []
    property int lane: 0
    property string language: "en"
    signal formatPicked(string format)
    signal lanePicked(int lane)
    signal importRequested(int lane, string language)
    signal exportRequested(int lane)
    signal addCueRequested(string text, int lane, string language)
    // `clip` is the clip a caption moves with, or null. Clips cut from one recording share captions, so
    // one id can be shown on several clips.
    signal cueTextEdited(string id, var clip, string text)
    signal cueTimesEdited(string id, var clip, real start, real end)
    signal cueOpened(string key, real start) // or "" when it is closed
    signal cueSplitRequested(string id, var clip)
    signal cueMergeRequested(string id)
    signal cueRemoveRequested(string id)
    signal cueStyleEdited(string id, var style)
    signal removeAllRequested
    // Asks what attaching would do; the answer comes back in `attachPlan`.
    signal attachPlanRequested
    signal attachRequested
    property var attachPlan: null
    readonly property bool _loose: cues.some(function (cue) { return cue.clip === null })
    on_LooseChanged: attachPlan = null
    function _key(cue) { return cue.id + ":" + cue.clip }
    function _planText(plan) {
        if (plan.attached === 0)
            return qsTr("No caption lies on a clip with sound.")
        var parts = [plan.attached === 1 ? qsTr("1 caption will move with its clip.") : qsTr("%n captions will move with their clips.", "", plan.attached)]
        if (plan.shortened > 0)
            parts.push(plan.shortened === 1 ? qsTr("1 reaches past the end of the clip and will be shortened.") : qsTr("%n reach past the end of the clip and will be shortened.", "", plan.shortened))
        if (plan.left > 0)
            parts.push(plan.left === 1 ? qsTr("1 has no clip with sound and will stay in place.") : qsTr("%n have no clip with sound and will stay in place.", "", plan.left))
        return parts.join(" ")
    }
    property int fpsNum: 30
    property int fpsDen: 1
    property string openCue: "" // the caption that shows its settings, by `_key`; the host sets it
    function _reveal() {
        var at = laneCues.findIndex(function (cue) { return root._key(cue) === root.openCue })
        if (at >= 0)
            cueList.positionViewAtIndex(at, ListView.Beginning)
    }
    onOpenCueChanged: Qt.callLater(_reveal)
    Component.onCompleted: Qt.callLater(_reveal)
    readonly property var laneCues: cues.filter(function (cue) { return cue.lane === root.lane })
    readonly property var _noCue: ({ id: "", clip: null, text: "", start: 0, start_secs: 0, end_secs: 0,
                                     style: { color: "", size: 48, bold: false } })
    function _styled(cue, key, value) {
        var style = Object.assign({}, cue.style)
        style[key] = value
        cueStyleEdited(String(cue.id), style)
    }
    signal transcribeRequested
    property bool canTranscribe: false

    spacing: Theme.space1
    Segmented {
        Layout.fillWidth: true
        name: qsTr("Caption language track")
        model: [{ value: 0, label: qsTr("Primary") }, { value: 1, label: qsTr("Second language") }]
        selection: root.lane
        onPicked: (index, value) => root.lanePicked(value)
    }
    Field {
        Layout.fillWidth: true
        visible: root.lane > 0
        name: qsTr("Second language tag")
        text: root.language
        placeholder: qsTr("e.g. es")
        onEdited: value => root.language = value
    }
    Section {
        Layout.fillWidth: true
        title: qsTr("From speech, import, export")
        expanded: root.cues.length === 0
        ColumnLayout {
            width: parent.width
            spacing: Theme.space1
            ActionRow {
                visible: root.lane === 0
                Layout.fillWidth: true
                icon: "mic"
                title: qsTr("Caption the speech")
                subtitle: root.canTranscribe ? qsTr("Writes captions from the selected clip or media") : qsTr("Select a clip with sound first")
                name: qsTr("Create captions from speech")
                enabled: root.canTranscribe
                onActivated: root.transcribeRequested()
            }
            ActionRow {
                Layout.fillWidth: true
                icon: "captions"
                title: root.lane === 0 ? qsTr("Import primary captions") : qsTr("Import second-language captions")
                subtitle: qsTr("SRT, VTT, LRC or ASS; no translation")
                name: qsTr("Import captions")
                onActivated: root.importRequested(root.lane, root.lane === 0 ? "" : root.language)
            }
            Segmented {
                Layout.fillWidth: true
                name: qsTr("Caption export format")
                model: root.formats.map(function (f) { return { value: f, label: f.toUpperCase() } })
                selection: root.formats.indexOf(root.format)
                onPicked: (index, value) => root.formatPicked(value)
            }
            ActionRow {
                Layout.fillWidth: true
                icon: "download"
                title: qsTr("Export selected caption track")
                subtitle: qsTr("%n lines as %1", "", root.laneCues.length).arg(root.format.toUpperCase())
                name: qsTr("Export selected caption track")
                enabled: root.laneCues.length > 0
                onActivated: root.exportRequested(root.lane)
            }
            ActionRow {
                Layout.fillWidth: true
                icon: "trash"
                title: qsTr("Remove all captions")
                danger: true
                chevron: false
                name: qsTr("Remove all captions")
                enabled: root.cues.length > 0
                onActivated: root.removeAllRequested()
            }
        }
    }
    RowLayout {
        Layout.fillWidth: true
        Field {
            id: cueText
            Layout.fillWidth: true
            name: qsTr("New caption text")
            placeholder: qsTr("Caption text")
            onAccepted: addCue.activate()
        }
        Btn {
            id: addCue
            text: qsTr("Add")
            icon: "plus"
            name: qsTr("Add caption to selected track")
            enabled: cueText.text !== ""
            onActivated: {
                root.addCueRequested(cueText.text, root.lane, root.lane === 0 ? "" : root.language)
                cueText.text = ""
            }
        }
    }
    ActionRow {
        Layout.fillWidth: true
        visible: root._loose && root.attachPlan === null
        icon: "link"
        title: qsTr("Attach captions to clips")
        subtitle: qsTr("They then follow every cut and move")
        name: qsTr("Attach captions to clips")
        onActivated: root.attachPlanRequested()
    }
    ColumnLayout {
        Layout.fillWidth: true
        visible: root._loose && root.attachPlan !== null
        spacing: Theme.space1
        Txt {
            objectName: "attachPlan"
            Layout.fillWidth: true
            text: root.attachPlan ? root._planText(root.attachPlan) : ""
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        RowLayout {
            Btn {
                text: qsTr("Attach")
                name: qsTr("Attach captions")
                visible: root.attachPlan !== null && root.attachPlan.attached > 0
                onActivated: root.attachRequested()
            }
            Btn {
                text: qsTr("Close")
                name: qsTr("Close attach captions")
                onActivated: root.attachPlan = null
            }
        }
    }
    ListView {
        id: cueList
        Layout.fillWidth: true
        Layout.fillHeight: true
        Layout.rightMargin: Theme.phone ? 0 : -Theme.space3 // the lane of its bar
        clip: true
        model: root.laneCues.length
        boundsBehavior: Flickable.StopAtBounds
        spacing: Theme.space1
        delegate: ColumnLayout {
            id: row
            required property int index
            readonly property var modelData: root.laneCues[index] || root._noCue
            width: ListView.view ? ListView.view.width - (Theme.phone ? 0 : Theme.space3) : 0
            Rectangle {
                Layout.fillWidth: true
                implicitHeight: Theme.rowTall
                radius: Theme.radiusSmall
                color: Theme.raised
                border.width: Theme.borderWidth
                border.color: Theme.border
                Interactive {
                    anchors.fill: parent
                    name: (modelData.clip !== null ? qsTr("Edit cue %1, moves with its clip") : qsTr("Edit cue %1")).arg(modelData.text)
                    onActivated: {
                        var key = root._key(modelData)
                        root.cueOpened(root.openCue === key ? "" : key, modelData.start)
                    }
                    RowLayout {
                        anchors.fill: parent
                        anchors.leftMargin: Theme.space3
                        anchors.rightMargin: Theme.space3
                        Txt { text: modelData.text; elide: Text.ElideRight; Layout.fillWidth: true }
                        Icon {
                            visible: modelData.clip !== null
                            name: "link"
                            size: Theme.iconSizeSmall
                            color: Theme.muted
                        }
                        Timecode { ticks: modelData.start; fpsNum: root.fpsNum; fpsDen: root.fpsDen; muted: true }
                    }
                }
            }
            ColumnLayout {
                visible: root.openCue === root._key(modelData)
                Layout.fillWidth: true
                spacing: Theme.space1
                Field {
                    Layout.fillWidth: true
                    name: qsTr("Caption text")
                    follows: row.modelData.text
                    onCommitted: text => root.cueTextEdited(String(row.modelData.id), row.modelData.clip, text)
                }
                RowLayout {
                    Layout.fillWidth: true
                    Field {
                        Layout.fillWidth: true
                        name: qsTr("Caption start timecode")
                        mono: true
                        follows: Format.timecode(row.modelData.start, root.fpsNum, root.fpsDen)
                        onCommitted: text => {
                            var ticks = Format.parseTimecode(text, root.fpsNum, root.fpsDen)
                            if (ticks >= 0 && ticks < row.modelData.end)
                                root.cueTimesEdited(String(row.modelData.id), row.modelData.clip, ticks, row.modelData.end)
                        }
                    }
                    Field {
                        Layout.fillWidth: true
                        name: qsTr("Caption end timecode")
                        mono: true
                        follows: Format.timecode(row.modelData.end, root.fpsNum, root.fpsDen)
                        onCommitted: text => {
                            var ticks = Format.parseTimecode(text, root.fpsNum, root.fpsDen)
                            if (ticks > row.modelData.start)
                                root.cueTimesEdited(String(row.modelData.id), row.modelData.clip, row.modelData.start, ticks)
                        }
                    }
                    IconBtn { icon: "trash"; name: qsTr("Remove caption"); onActivated: root.cueRemoveRequested(String(row.modelData.id)) }
                }
                ColorField {
                    name: qsTr("Caption colour")
                    follows: row.modelData.style.color || ""
                    alphaEnabled: false
                    onPicked: hex => root._styled(row.modelData, "color", hex)
                }
                ParamSlider {
                    Layout.fillWidth: true
                    label: qsTr("Text size")
                    from: 1
                    to: 4000
                    step: 1
                    decimals: 0
                    follows: row.modelData.style.size
                    defaultValue: 48
                    onMoved: value => root._styled(row.modelData, "size", value)
                }
                Check {
                    text: qsTr("Bold")
                    name: qsTr("Bold caption")
                    follows: row.modelData.style.bold
                    onToggled: value => root._styled(row.modelData, "bold", value)
                }
                RowLayout {
                    Layout.fillWidth: true
                    IconBtn { icon: "scissors"; name: qsTr("Split cue at playhead"); onActivated: root.cueSplitRequested(String(row.modelData.id), row.modelData.clip) }
                    IconBtn { icon: "merge"; name: qsTr("Merge cue with next"); onActivated: root.cueMergeRequested(String(row.modelData.id)) }
                }
            }
        }
        ScrollBar.vertical: ThemedScrollBar {}
    }
}
