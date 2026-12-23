import QtQuick
import QtQuick.Layouts

// Colour grading of the selected clip: a look (a LUT from the project or included with the app), tone
// curves, and hue / saturation / luminance for one range of colours at a time.
// Properties: inspector, luts [{id, name}] (the project's), included [{key, name}] (the app's),
//   ranges (HSL range ids). Signals: lutPicked(id), includedPicked(key), lutCleared(),
//   importRequested(), curvesEdited(var curves) (channel -> [{x, y}]), hslEdited(var shift).
ColumnLayout {
    id: root
    property var inspector: ({})
    property var luts: []
    property var included: []
    property var ranges: []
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
    EmptyState {
        visible: !root.hasClip
        Layout.fillWidth: true
        Layout.fillHeight: true
        icon: "pipette"
        title: "No clip selected"
        hint: "Select a clip to grade its colour"
    }
    Segmented {
        visible: root.hasClip
        Layout.fillWidth: true
        name: "Colour tools"
        model: [{ value: "looks", label: "Looks" }, { value: "curves", label: "Curves" }, { value: "ranges", label: "Ranges" }]
        selection: root.page
        onPicked: index => root.page = index
    }
    OptionGrid {
        visible: root.hasClip && root.page === 0
        Layout.fillWidth: true
        Layout.fillHeight: true
        name: "Colour looks"
        icon: "pipette"
        noneLabel: "None"
        model: root.luts.map(function (l) { return { id: String(l.id), name: l.name } })
                .concat(root.included.map(function (l) { return { id: "key:" + l.key, name: l.name } }))
        current: root.inspector.lut === null || root.inspector.lut === undefined ? "" : String(root.inspector.lut)
        onPicked: id => id.startsWith("key:") ? root.includedPicked(id.slice(4)) : root.lutPicked(id)
        onCleared: root.lutCleared()
    }
    Btn {
        visible: root.hasClip && root.page === 0
        Layout.fillWidth: true
        text: "Import a .cube look"
        icon: "plus"
        onActivated: root.importRequested()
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
        name: "Colour range"
        model: root.ranges.map(function (r) { return { value: r, label: Format.label(r) } })
        selection: root.rangeIndex
        onPicked: index => root.rangeIndex = index
    }
    Repeater {
        model: [{ key: "hue", label: "Hue" }, { key: "saturation", label: "Saturation" }, { key: "luminance", label: "Luminance" }]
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
