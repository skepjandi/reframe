import QtQuick
import QtQuick.Layouts

// Colour grading of the selected clip: a look (a LUT from the project or included with the app), tone
// curves, and hue / saturation / luminance for one range of colours at a time. The scopes can stay above it.
// Properties: inspector, luts [{id, name, lut_colors}] (the project's), included [{key, name}] (the app's),
//   ranges (HSL range ids), scales, hdr and generation (see ScopesView), measuring (the scopes are shown).
//   Signals: measuringToggled(bool), lutColorsEdited(id, colors) ({input, output}), lutPicked(id), includedPicked(key), lutCleared(),
//   importRequested(), curvesEdited(var curves) (channel -> [{x, y}]), hslEdited(var shift).
ColumnLayout {
    id: root
    property var inspector: ({})
    property var luts: []
    property var included: []
    property var ranges: []
    property var scales: null
    property bool hdr: false
    property string generation: ""
    property bool measuring: false
    signal measuringToggled(bool on)
    signal lutColorsEdited(string id, var colors)
    readonly property var look: {
        for (var i = 0; i < luts.length; i++)
            if (hasClip && luts[i].id === inspector.lut)
                return luts[i]
        return null
    }
    readonly property var _tableColors: [{ value: "normal", label: qsTr("Normal") }, { value: "hlg", label: qsTr("HLG") }, { value: "pq", label: qsTr("PQ") }]
    function _tableIndex(key) {
        return look === null ? 0 : Math.max(0, _tableColors.findIndex(function (c) { return c.value === look.lut_colors[key] }))
    }
    function _editTable(key, value) {
        var next = Object.assign({}, look.lut_colors)
        next[key] = value
        lutColorsEdited(String(look.id), next)
    }
    property int page: 0
    property int rangeIndex: 0
    readonly property bool hasClip: inspector.clip !== null && inspector.clip !== undefined && inspector.kind !== "audio"
    signal lutPicked(string id)
    signal includedPicked(string key)
    signal lutCleared
    signal importRequested
    signal curvesEdited(var curves)
    signal hslEdited(var shift)

    readonly property var _flatCurves: {
        var out = {}
        var channels = ["master", "red", "green", "blue"]
        for (var c = 0; c < channels.length; c++) {
            var points = (inspector.curves || {})[channels[c]]
            if (points === undefined)
                continue
            out[channels[c]] = []
            for (var i = 0; i < points.length; i++)
                out[channels[c]].push(points[i].x, points[i].y)
        }
        return out
    }
    function _editCurve(channel, flat) {
        var next = Object.assign({}, inspector.curves)
        next[channel] = []
        for (var i = 0; i + 1 < flat.length; i += 2)
            next[channel].push({ x: flat[i], y: flat[i + 1] })
        curvesEdited(next)
    }
    readonly property var _shift: {
        var range = ranges[rangeIndex]
        var all = inspector.hsl || []
        for (var i = 0; i < all.length; i++)
            if (all[i].range === range)
                return all[i]
        return { range: range, hue: 0, saturation: 0, luminance: 0 }
    }
    function _editShift(key, value) {
        var next = Object.assign({}, _shift)
        next[key] = value
        hslEdited(next)
    }

    spacing: Theme.space2
    Check {
        Layout.fillWidth: true
        text: qsTr("Show scopes")
        follows: root.measuring
        onToggled: on => root.measuringToggled(on)
    }
    ScopesView {
        visible: root.measuring
        Layout.fillWidth: true
        scales: root.scales
        hdr: root.hdr
        generation: root.generation
    }
    EmptyState {
        visible: !root.hasClip && root.page !== 0
        Layout.fillWidth: true
        Layout.fillHeight: true
        icon: "pipette"
        title: qsTr("No clip selected")
        hint: qsTr("Select a clip to grade its colour")
    }
    Segmented {
        visible: root.hasClip
        Layout.fillWidth: true
        name: qsTr("Colour tools")
        model: [{ value: "looks", label: qsTr("Looks") }, { value: "curves", label: qsTr("Curves") }, { value: "ranges", label: qsTr("Ranges") }]
        selection: root.page
        onPicked: index => root.page = index
    }
    OptionGrid {
        visible: root.page === 0
        Layout.fillWidth: true
        Layout.fillHeight: true
        name: qsTr("Colour looks")
        icon: "pipette"
        noneLabel: qsTr("None")
        model: root.luts.map(function (l) { return { id: String(l.id), name: l.name, previewId: String(l.id) } })
                .concat(root.included.map(function (l) { return { id: "key:" + l.key, name: l.name, previewId: l.key.split("/").pop() } }))
        previewKind: "lut"
        previewClip: root.hasClip ? root.inspector.clip : 0
        previewKey: root.inspector.preview_key || "base"
        choicesEnabled: root.hasClip
        current: root.inspector.lut === null || root.inspector.lut === undefined ? "" : String(root.inspector.lut)
        onPicked: id => id.startsWith("key:") ? root.includedPicked(id.slice(4)) : root.lutPicked(id)
        onCleared: root.lutCleared()
    }
    Btn {
        visible: root.hasClip && root.page === 0
        Layout.fillWidth: true
        text: qsTr("Import a .cube look")
        icon: "plus"
        onActivated: root.importRequested()
    }
    Repeater {
        model: [{ key: "input", label: qsTr("Look is made for"), normal: qsTr("Normal, camera log") }, { key: "output", label: qsTr("Look gives"), normal: qsTr("Normal") }]
        delegate: RowLayout {
            id: tableRow
            required property var modelData
            visible: root.page === 0 && root.look !== null
            Layout.fillWidth: true
            Txt { text: tableRow.modelData.label; muted: true; Layout.fillWidth: true }
            Dropdown {
                name: tableRow.modelData.label
                model: root._tableColors.map(function (c) { return c.value === "normal" ? { value: c.value, label: tableRow.modelData.normal } : c })
                selection: root._tableIndex(tableRow.modelData.key)
                onPicked: (index, value) => root._editTable(tableRow.modelData.key, value)
            }
        }
    }
    CurvesPanel {
        visible: root.hasClip && root.page === 1
        Layout.fillWidth: true
        Layout.fillHeight: true
        follows: root._flatCurves
        onCurveChanged: (channel, points) => root._editCurve(channel, points)
        onCurveCommitted: channel => root._editCurve(channel, curves[channel])
        onCurveReset: channel => root._editCurve(channel, [])
    }
    Dropdown {
        visible: root.hasClip && root.page === 2
        Layout.fillWidth: true
        name: qsTr("Colour range")
        model: root.ranges.map(function (r) { return { value: r, label: Format.label(r) } })
        selection: root.rangeIndex
        onPicked: index => root.rangeIndex = index
    }
    Repeater {
        model: [{ key: "hue", label: qsTr("Hue") }, { key: "saturation", label: qsTr("Saturation") }, { key: "luminance", label: qsTr("Luminance") }]
        delegate: ParamSlider {
            required property var modelData
            visible: root.hasClip && root.page === 2
            Layout.fillWidth: true
            label: modelData.label
            from: -100
            to: 100
            step: 1
            follows: root._shift[modelData.key]
            onMoved: v => root._editShift(modelData.key, v)
        }
    }
    Item { visible: root.hasClip && root.page === 2; Layout.fillHeight: true }
}
