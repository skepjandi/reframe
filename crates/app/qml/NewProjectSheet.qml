import QtQuick

// What to make: a video, a photo or a design, and its size. The same dialog on every device; Enter makes a
// video at once. Properties: presets (the registry's aspect list [{id, label, ratio_w, ratio_h, width,
// height}]), purposes (what a picture can be for [{id, name, sizes}]), canAsk (an AI provider is set up),
// photo (a file that is already chosen, "" for none), words (what the agent is told; kept until `done`).
// Signals: chosen({kind, width, height, purpose, photo, words}), drawingRequested() for a design from a file.
Modal {
    id: root
    property var presets: []
    property var purposes: []
    property bool canAsk: false
    property string photo: ""
    property alias words: wish.text
    property string kind: "video"
    property int current: 0
    property int purposeIndex: -1 // of a design: -1 is a size of its own
    property int sideWidth: 1080
    property int sideHeight: 1080
    signal chosen(var project)
    signal drawingRequested // a design begins with an SVG file

    title: qsTr("New project")
    acceptText: kind !== "photo" ? qsTr("Create project") : photo === "" ? qsTr("Choose a photo") : qsTr("Open the photo")

    function start(with_) {
        kind = with_ && with_.photo ? "photo" : "video"
        photo = with_ && with_.photo ? with_.photo : ""
        if (with_ && with_.words)
            words = with_.words
        purposeIndex = -1
        _shape(Math.max(0, presets.findIndex(function (preset) { return preset.id === "vertical9x16" })))
        open()
    }
    // the words were used; until then they stay, whatever happens to the dialog
    function done() {
        words = ""
    }
    function _shape(index) {
        current = index
        purposeIndex = -1
        if (index < presets.length) {
            sideWidth = presets[index].width
            sideHeight = presets[index].height
        }
    }
    function _purpose(index) {
        purposeIndex = index
        if (index >= 0) {
            current = -1
            sideWidth = purposes[index].sizes[0][0]
            sideHeight = purposes[index].sizes[0][1]
        }
    }
    onAccepted: chosen({ kind: kind, width: sideWidth, height: sideHeight, photo: photo, words: words.trim(),
                         purpose: kind === "design" && purposeIndex >= 0 ? purposes[purposeIndex].id : "" })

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

        Segmented {
            width: parent.width
            name: qsTr("What to make")
            model: [{ value: "video", label: qsTr("Video"), icon: "clapperboard" }, { value: "photo", label: qsTr("Photo"), icon: "image" },
                    { value: "design", label: qsTr("Design"), icon: "square-pen" }]
            selection: ["video", "photo", "design"].indexOf(root.kind)
            onPicked: (index, value) => {
                root.kind = value
                if (value === "video" && root.current < 0)
                    root._shape(0)
            }
        }
        Hint {
            text: root.kind === "video" ? qsTr("Clips on a timeline.")
                : root.kind === "design" ? qsTr("An empty picture to draw and write on. It can become a video later.")
                : root.photo === "" ? qsTr("Choose a photo to work on. The file itself is not changed.")
                : qsTr("“%1” opens to be worked on. The file itself is not changed.").arg(root.photo.replace(/^.*[\\/]/, ""))
        }
        Dropdown {
            visible: root.kind === "design" && root.purposes.length > 0
            width: parent.width
            name: qsTr("What it is for")
            model: [{ value: "", label: qsTr("A size of its own") }].concat(root.purposes.map(function (purpose) { return { value: purpose.id, label: purpose.name } }))
            selection: root.purposeIndex + 1
            onPicked: (index, value) => root._purpose(index - 1)
        }
        Grid {
            id: grid
            visible: root.kind !== "photo"
            columns: 4
            spacing: Theme.space2
            readonly property real cell: Math.floor((parent.width - 3 * spacing) / 4)
            Repeater {
                model: root.presets
                delegate: Interactive {
                    id: tile
                    required property int index
                    required property var modelData
                    readonly property bool on: root.current === index
                    width: grid.cell
                    height: Theme.rowTall + Theme.space4
                    name: qsTr("Canvas %1").arg(modelData.label)
                    selected: on
                    Accessible.role: Accessible.RadioButton
                    Accessible.checkable: true
                    Accessible.checked: on
                    onActivated: root._shape(index)
                    Rectangle {
                        anchors.fill: parent
                        radius: Theme.radiusSmall
                        color: tile.on ? Theme.selectedFill : Theme.raised
                        border.width: tile.on ? Theme.focusWidth : Theme.borderWidth
                        border.color: tile.on ? Theme.accent : Theme.border
                    }
                    Rectangle {
                        anchors.fill: parent
                        radius: Theme.radiusSmall
                        color: tile.stateLayer
                    }
                    Column {
                        anchors.centerIn: parent
                        spacing: Theme.space2
                        Item {
                            width: Theme.controlHeight
                            height: width
                            anchors.horizontalCenter: parent.horizontalCenter
                            ShapeMark {
                                anchors.centerIn: parent
                                shape: ({ w: tile.modelData.ratio_w, h: tile.modelData.ratio_h })
                                size: parent.width
                                color: tile.on ? Theme.accent : Theme.muted
                            }
                        }
                        Txt {
                            text: tile.modelData.label
                            small: true
                            mono: true
                            color: tile.on ? Theme.accent : Theme.text
                            anchors.horizontalCenter: parent.horizontalCenter
                        }
                    }
                }
            }
        }
        Txt {
            visible: root.kind === "video"
            text: qsTr("%1 × %2 px").arg(root.sideWidth).arg(root.sideHeight)
            muted: true
            small: true
            mono: true
        }
        Row {
            visible: root.kind === "design"
            width: parent.width
            spacing: Theme.gap
            NumberField {
                width: (parent.width - parent.spacing) / 2
                name: qsTr("Width in pixels")
                from: 16
                to: 8192
                suffix: qsTr("px wide")
                follows: root.sideWidth
                onEdited: value => { root.current = root.purposeIndex = -1; root.sideWidth = value }
            }
            NumberField {
                width: (parent.width - parent.spacing) / 2
                name: qsTr("Height in pixels")
                from: 16
                to: 8192
                suffix: qsTr("px high")
                follows: root.sideHeight
                onEdited: value => { root.current = root.purposeIndex = -1; root.sideHeight = value }
            }
        }
        Btn {
            visible: root.kind === "design"
            text: qsTr("Begin with an SVG file")
            icon: "folder-open"
            onActivated: root.drawingRequested()
        }
        Field {
            id: wish
            visible: root.canAsk
            width: parent.width
            name: qsTr("Describe what you want to make")
            placeholder: qsTr("Describe what you want to make, or leave it empty")
            icon: "bot"
            onAccepted: root.accept()
        }
    }
}
