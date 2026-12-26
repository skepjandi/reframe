import QtQuick

// Thumbnails, covers and store screenshots of the project. Properties: stills, moments (as published
// with the project), purposes (from `still_purposes`), templates, playhead (ticks), hasVideo, revision, edit (an
// action of the editor). Signals: stillPicked(id) (show it in the player), exportRequested(ids).
Modal {
    id: root
    property var stills: []
    property var moments: ({ state: "idle" })
    property var purposes: []
    property var templates: [] // {id, name}
    property int templateIndex: 0 // 0 is none
    property real playhead: 0
    property bool hasVideo: false
    property real revision: 0
    property var edit: function (action, args) { return ({ ok: false }) }
    // what the next still is for: an index into `purposes`
    property int purposeIndex: 0
    readonly property var purpose: purposes[purposeIndex] || null
    readonly property var found: moments.state === "finished" ? moments.moments : []
    signal stillPicked(var still)
    signal exportRequested(var stills)
    // what a camera wrote into a photo: "none", "without_place" or "all"
    property string cameraData: "none"
    signal cameraDataPicked(string what)

    title: qsTr("Thumbnails and pictures")
    acceptText: qsTr("Done")
    rejectText: ""

    function make(at) {
        var wanted = { purpose: purpose.id, title: title.text }
        if (templateIndex > 0)
            wanted.template = templates[templateIndex - 1].id
        if (at !== null)
            wanted.at = String(at)
        if (edit("add_still", wanted).ok)
            close()
    }

    component Hint: Txt {
        width: parent.width
        muted: true
        small: true
        wrapMode: Text.WordWrap
        elide: Text.ElideNone
    }

    PopupMenu {
        id: menu
        property var still: null
        name: still ? still.name : qsTr("Picture")
        model: [{ id: "copy", label: qsTr("Same design for \u201C%1\u201D").arg(root.purpose ? root.purpose.name : ""), icon: "copy" },
                { id: "export", label: qsTr("Export this one"), icon: "upload" },
                { separator: true },
                { id: "remove", label: qsTr("Delete"), icon: "trash", danger: true }]
        onTriggered: (index, entry) => {
            if (entry.id === "copy" && root.edit("copy_still", { still: still.id, purpose: root.purpose.id }).ok)
                root.close()
            else if (entry.id === "export")
                root.exportRequested([still.id])
            else if (entry.id === "remove")
                root.edit("remove_still", { still: still.id })
        }
    }

    Column {
        x: Theme.space4
        width: parent.width - 2 * Theme.space4
        spacing: Theme.space3

        Column {
            width: parent.width
            spacing: Theme.space2
            visible: root.stills.length > 0
            Repeater {
                model: root.stills
                Row {
                    id: row
                    required property var modelData
                    width: parent.width
                    spacing: Theme.gap
                    Interactive {
                        width: parent.width - more.width - parent.spacing
                        height: Theme.rowTall + Theme.space2
                        name: qsTr("Open %1, %2").arg(row.modelData.name).arg(row.modelData.about)
                        Accessible.role: Accessible.Button
                        onActivated: { root.stillPicked(row.modelData.id); root.close() }
                        Rectangle {
                            id: frame
                            width: parent.height * 16 / 9
                            height: parent.height
                            radius: Theme.radiusSmall
                            color: Theme.stage
                            clip: true
                            Image {
                                anchors.fill: parent
                                fillMode: Image.PreserveAspectFit
                                asynchronous: true
                                source: "image://thumbs/still/" + row.modelData.id + "/128/" + root.revision
                            }
                        }
                        Column {
                            anchors.left: frame.right
                            anchors.leftMargin: Theme.gap
                            anchors.right: parent.right
                            anchors.verticalCenter: parent.verticalCenter
                            Txt { width: parent.width; text: row.modelData.name }
                            Txt { width: parent.width; text: row.modelData.about; muted: true; small: true }
                            Txt { width: parent.width; visible: row.modelData.problem !== ""; text: Format.told(row.modelData.problem); color: Theme.danger; small: true }
                        }
                    }
                    IconBtn {
                        id: more
                        anchors.verticalCenter: parent.verticalCenter
                        icon: "ellipsis"
                        name: qsTr("More for %1").arg(row.modelData.name)
                        onActivated: { menu.still = row.modelData; menu.openAt(more) }
                    }
                }
            }
            Row {
                width: parent.width
                spacing: Theme.gap
                Txt { text: qsTr("Camera data of a photo"); height: Theme.controlHeight; verticalAlignment: Text.AlignVCenter }
                Dropdown {
                    name: qsTr("Camera data of a photo")
                    readonly property var kinds: ["none", "without_place", "all"]
                    model: [{ value: "none", label: qsTr("Leave it out") }, { value: "without_place", label: qsTr("Keep it, without the place") },
                            { value: "all", label: qsTr("Keep it, with the place") }]
                    selection: kinds.indexOf(root.cameraData)
                    onPicked: (index, value) => root.cameraDataPicked(value)
                }
            }
            Btn {
                text: root.stills.length === 1 ? qsTr("Export it") : qsTr("Export all")
                icon: "upload"
                onActivated: root.exportRequested([])
            }
        }

        Txt {
            text: qsTr("A new one")
            font.weight: Font.DemiBold
            Accessible.role: Accessible.Heading
        }
        Dropdown {
            width: parent.width
            name: qsTr("What it is for")
            model: root.purposes.map(function (purpose) { return { value: purpose.id, label: purpose.name } })
            selection: root.purposeIndex
            onPicked: (index, value) => root.purposeIndex = index
        }
        Hint {
            visible: root.purpose !== null
            text: root.purpose === null ? "" : (root.purpose.megabytes
                      ? qsTr("%1 × %2, at most %3 MB.").arg(root.purpose.sizes[0][0]).arg(root.purpose.sizes[0][1]).arg(Math.round(root.purpose.megabytes))
                      : qsTr("%1 × %2.").arg(root.purpose.sizes[0][0]).arg(root.purpose.sizes[0][1]))
                  + " " + qsTr("Rules from %1, read on %2.").arg(root.purpose.source.split("/")[2]).arg(root.purpose.checked)
        }
        Dropdown {
            visible: root.templates.length > 0
            width: parent.width
            name: qsTr("Design")
            model: [{ value: "", label: qsTr("No template") }].concat(root.templates.map(function (template) { return { value: template.id, label: template.name } }))
            selection: root.templateIndex
            onPicked: (index, value) => root.templateIndex = index
        }
        Field {
            id: title
            width: parent.width
            name: qsTr("Title on it")
            placeholder: qsTr("Title on it, or nothing")
        }
        Flow {
            width: parent.width
            spacing: Theme.gap
            Btn {
                visible: root.hasVideo
                text: qsTr("From this moment")
                variant: "primary"
                onActivated: root.make(root.playhead)
            }
            Btn { text: qsTr("Blank"); onActivated: root.make(null) }
            Btn {
                visible: root.hasVideo
                text: root.moments.state === "finished" ? qsTr("Look again") : qsTr("Find good moments")
                icon: "sparkles"
                enabled: root.moments.state !== "running"
                onActivated: root.edit("find_moments", {})
            }
        }
        Progress {
            visible: root.moments.state === "running"
            width: parent.width
            label: qsTr("Looking for sharp pictures with room for a title")
            indeterminate: true
        }
        Txt {
            visible: root.moments.state === "failed" && !!root.moments.error
            width: parent.width
            text: qsTr("The search stopped: %1.").arg(Format.told(root.moments.error))
            color: Theme.danger
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Hint {
            visible: root.moments.state === "finished"
            text: root.found.length > 0
                  ? (root.moments.eyes === true
                     ? qsTr("Sharp and bright, with a calm part for the title and open eyes. Small faces can be missed, so have a look yourself.")
                     : qsTr("Sharp and bright, with a calm part for the title. Look yourself whether everybody has their eyes open."))
                  : (root.moments.eyes === true
                     ? qsTr("No picture is sharp and bright enough and has open eyes. Go to a moment you like and choose \u201CFrom this moment\u201D.")
                     : qsTr("No picture is sharp and bright enough. Go to a moment you like and choose \u201CFrom this moment\u201D."))
        }
        Btn {
            visible: root.moments.state === "finished" && root.moments.eyes !== true
            text: qsTr("Look for open eyes, too")
            icon: "eye"
            onActivated: root.edit("find_moments", { eyes: true })
        }
        Flow {
            width: parent.width
            spacing: Theme.gap
            Repeater {
                model: root.found
                MediaCell {
                    required property var modelData
                    title: qsTr("At %1").arg(Format.duration(modelData.at))
                    kind: "image"
                    source: "image://thumbs/moment/" + modelData.at + "/128/" + root.revision
                    onActivated: root.make(modelData.at)
                }
            }
        }
    }
}
