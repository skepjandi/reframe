import QtQuick

// How pictures of the project are written: which, in which format and how large. Properties: stills, current
// (the id of the open one, 0 for none), layers (the ids of the selected layers), cameraData.
// Signals: wanted(args) (for `export_stills`), copyRequested(format, scale), cameraDataPicked(what).
Modal {
    id: root
    property var stills: []
    property real current: 0
    property var layers: []
    property string cameraData: "none"
    property string what: "one" // or "layers", "all"
    property string format: ""
    property real larger: 1
    signal wanted(var args)
    signal copyRequested(string format, real scale)
    signal cameraDataPicked(string what)

    readonly property var still: stills.filter(function (own) { return own.id === root.current })[0] || stills[0] || null
    readonly property bool pixels: format !== "svg" && format !== "pdf"
    readonly property var kinds: [
        { value: "one", label: root.still ? qsTr("“%1”").arg(root.still.name) : "" },
        { value: "layers", label: qsTr("Only the selected layers") },
        { value: "all", label: qsTr("All pictures (%1)").arg(root.stills.length) }
    ].filter(function (kind) { return kind.value === "layers" ? root.layers.length > 0 && root.current > 0 : kind.value !== "all" || root.stills.length > 1 })
    readonly property var formats: [
        { value: "png", label: "PNG" }, { value: "jpeg", label: "JPEG" }, { value: "webp", label: "WebP" }, // not text
        { value: "svg", label: "SVG" }, { value: "pdf", label: "PDF" } // not text
    ]

    title: qsTr("Export pictures")
    acceptText: qsTr("Export")

    function start(id, all) {
        current = id
        what = all ? "all" : "one"
        larger = 1
        // what takes it says the format; a file for a shop cannot be an SVG
        format = still && still.purpose !== "" ? "" : "png"
        open()
    }
    onAccepted: wanted({
        stills: what === "all" ? [] : still ? [still.id] : [],
        layers: what === "layers" ? layers : [],
        format: format === "" ? null : format,
        scale: larger
    })

    component Hint: Txt {
        width: parent.width
        muted: true
        small: true
        wrapMode: Text.WordWrap
        elide: Text.ElideNone
    }

    Column {
        x: Theme.space4
        width: parent.width - 2 * Theme.space4
        spacing: Theme.space3

        Dropdown {
            visible: root.kinds.length > 1
            width: parent.width
            name: qsTr("What to export")
            model: root.kinds
            selection: Math.max(0, root.kinds.findIndex(function (kind) { return kind.value === root.what }))
            onPicked: (index, value) => root.what = value
        }
        Segmented {
            width: parent.width
            name: qsTr("Format")
            model: root.formats
            selection: root.formats.findIndex(function (format) { return format.value === root.format })
            onPicked: (index, value) => root.format = value
        }
        Hint {
            text: root.format === "" ? qsTr("The format and size are those that %1 takes.").arg(root.still ? root.still.about : "")
                : root.format === "svg" ? qsTr("Shapes and text stay editable in other programs. Photos and effects are pictures in the file.")
                : root.format === "pdf" ? qsTr("One file with a page for each. Text can be selected and searched; a pixel is a point.")
                : root.format === "jpeg" ? qsTr("Small, for photos. Nothing can be see-through.")
                : root.format === "webp" ? qsTr("Smaller than PNG, without loss.") : qsTr("Without loss, and see-through where nothing is.")
        }
        Row {
            visible: root.format !== ""
            width: parent.width
            spacing: Theme.gap
            Segmented {
                width: (parent.width - parent.spacing) / 2
                name: qsTr("How many times larger")
                model: [{ value: 1, label: "1×" }, { value: 2, label: "2×" }, { value: 3, label: "3×" }]
                selection: [1, 2, 3].indexOf(root.larger)
                onPicked: (index, value) => root.larger = value
            }
            NumberField {
                visible: root.what === "one" && root.still !== null
                width: (parent.width - parent.spacing) / 2
                name: qsTr("Width in pixels")
                from: 16
                to: 16384
                suffix: qsTr("px wide")
                follows: root.still ? Math.round(root.still.width * root.larger) : 0
                onEdited: value => root.larger = value / root.still.width
            }
        }
        Row {
            visible: root.pixels
            width: parent.width
            spacing: Theme.gap
            Txt { text: qsTr("Camera data of a photo"); height: Theme.controlHeight; verticalAlignment: Text.AlignVCenter }
            Dropdown {
                name: qsTr("Camera data of a photo")
                model: [{ value: "none", label: qsTr("Leave it out") }, { value: "without_place", label: qsTr("Keep it, without the place") },
                        { value: "all", label: qsTr("Keep it, with the place") }]
                selection: ["none", "without_place", "all"].indexOf(root.cameraData)
                onPicked: (index, value) => root.cameraDataPicked(value)
            }
        }
        Btn {
            visible: root.what !== "all" && (root.format === "png" || root.format === "svg")
            text: qsTr("Copy instead")
            name: qsTr("Copy to the clipboard")
            icon: "copy"
            onActivated: { root.copyRequested(root.format, root.larger); root.close() }
        }
    }
}
