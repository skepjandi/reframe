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

    title: "Thumbnails and pictures"
    acceptText: "Done"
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
        name: still ? still.name : "Picture"
        model: [{ id: "copy", label: "Same design for \u201C" + (root.purpose ? root.purpose.name : "") + "\u201D", icon: "copy" },
                { id: "export", label: "Export this one", icon: "upload" },
                { separator: true },
                { id: "remove", label: "Delete", icon: "trash", danger: true }]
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
                        name: "Open " + row.modelData.name + ", " + row.modelData.about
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
                            Txt { width: parent.width; visible: row.modelData.problem !== ""; text: row.modelData.problem; color: Theme.danger; small: true }
                        }
                    }
                    IconBtn {
                        id: more
                        anchors.verticalCenter: parent.verticalCenter
                        icon: "ellipsis"
                        name: "More for " + row.modelData.name
                        onActivated: { menu.still = row.modelData; menu.openAt(more) }
                    }
                }
            }
            Btn {
                text: root.stills.length === 1 ? "Export it" : "Export all"
                icon: "upload"
                onActivated: root.exportRequested([])
            }
        }

        Txt {
            text: "A new one"
            font.weight: Font.DemiBold
            Accessible.role: Accessible.Heading
        }
        Dropdown {
            width: parent.width
            name: "What it is for"
            model: root.purposes.map(function (purpose) { return { value: purpose.id, label: purpose.name } })
            selection: root.purposeIndex
            onPicked: (index, value) => root.purposeIndex = index
        }
        Hint {
            visible: root.purpose !== null
            text: root.purpose === null ? "" : root.purpose.sizes[0][0] + " × " + root.purpose.sizes[0][1]
                  + (root.purpose.megabytes ? ", at most " + Math.round(root.purpose.megabytes) + " MB" : "")
                  + ". Rules from " + root.purpose.source.split("/")[2] + ", read on " + root.purpose.checked + "."
        }
        Dropdown {
            visible: root.templates.length > 0
            width: parent.width
            name: "Design"
            model: [{ value: "", label: "No template" }].concat(root.templates.map(function (template) { return { value: template.id, label: template.name } }))
            selection: root.templateIndex
            onPicked: (index, value) => root.templateIndex = index
        }
        Field {
            id: title
            width: parent.width
            name: "Title on it"
            placeholder: "Title on it, or nothing"
        }
        Flow {
            width: parent.width
            spacing: Theme.gap
            Btn {
                visible: root.hasVideo
                text: "From this moment"
                variant: "primary"
                onActivated: root.make(root.playhead)
            }
            Btn { text: "Blank"; onActivated: root.make(null) }
            Btn {
                visible: root.hasVideo
                text: root.moments.state === "finished" ? "Look again" : "Find good moments"
                icon: "sparkles"
                enabled: root.moments.state !== "running"
                onActivated: root.edit("find_moments", {})
            }
        }
        Progress {
            visible: root.moments.state === "running"
            width: parent.width
            label: "Looking for sharp pictures with room for a title"
            indeterminate: true
        }
        Txt {
            visible: root.moments.state === "failed" && !!root.moments.error
            width: parent.width
            text: "The search stopped: " + (root.moments.error || "") + "."
            color: Theme.danger
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Hint {
            visible: root.moments.state === "finished"
            text: root.found.length > 0 ? "Sharp and bright, with a calm part for the title. Look yourself whether everybody has their eyes open."
                                        : "No picture is sharp and bright enough. Go to a moment you like and choose \u201CFrom this moment\u201D."
        }
        Flow {
            width: parent.width
            spacing: Theme.gap
            Repeater {
                model: root.found
                MediaCell {
                    required property var modelData
                    title: "At " + Format.duration(modelData.at)
                    kind: "image"
                    source: "image://thumbs/moment/" + modelData.at + "/128/" + root.revision
                    onActivated: root.make(modelData.at)
                }
            }
        }
    }
}
