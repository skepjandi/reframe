import QtQuick

// What the video is for, and what the user likes. The brief belongs to the project and is undone like
// any edit; the notes at the end hold for every project. The agent reads both. Properties: brief and
// notes (as published), presets (aspect presets), media (the files of the project), edit (an action of the editor), run (the
// assistant's action).
Modal {
    id: root
    property var brief: ({})
    property var notes: []
    property var presets: []
    property var media: []
    readonly property var videos: media.filter(function (file) { return file.kind === "video" && !file.missing })
    property var edit: function (action, args) { return ({ ok: false }) }
    property var run: function (action, args) { return ({ ok: false }) }
    readonly property var lengths: [0, 15, 30, 60, 90, 180, 600].map(function (seconds) { return Format.secondsToTicks(seconds) })
    // a length the agent set is in the list, whatever it is
    readonly property var _lengths: lengths.indexOf(brief.length || 0) >= 0 ? lengths : lengths.concat([brief.length])
    readonly property var parts: [
        { key: "purpose", label: "What it is for", hint: "Show the new collection" },
        { key: "audience", label: "Who watches it", hint: "People who follow the shop" },
        { key: "platform", label: "Where it is shown", hint: "Instagram" },
        { key: "tone", label: "How it feels", hint: "Calm, with room to breathe" }
    ]

    title: "Brief"
    acceptText: "Done"
    rejectText: ""

    function set(key, value) {
        var change = {}
        change[key] = value
        edit("set_brief", change)
    }
    function mine(key) { return (brief.by_user || []).indexOf(key) >= 0 }
    function without(list, index) { return list.filter(function (_, at) { return at !== index }) }

    component Heading: Txt {
        width: parent.width
        font.weight: Font.DemiBold
        topPadding: Theme.space2
        Accessible.role: Accessible.Heading
    }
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
        spacing: Theme.space2

        Hint { text: "The agent reads this before it edits, and fills in what it understood. What you set yourself it leaves alone." }
        Repeater {
            model: root.parts
            Column {
                required property var modelData
                width: parent.width
                spacing: Theme.space1
                Txt { text: modelData.label + (root.mine(modelData.key) ? "" : root.brief[modelData.key] ? " · from the agent" : ""); muted: true; small: true }
                Field {
                    width: parent.width
                    name: modelData.label
                    placeholder: modelData.hint
                    follows: root.brief[modelData.key] || ""
                    onCommitted: text => root.set(modelData.key, text)
                }
            }
        }
        Row {
            width: parent.width
            spacing: Theme.gap
            Dropdown {
                width: (parent.width - parent.spacing) / 2
                name: "Length"
                model: root._lengths.map(function (ticks) { return { value: ticks, label: ticks === 0 ? "Any length" : "About " + Format.duration(ticks) } })
                selection: root._lengths.indexOf(root.brief.length || 0)
                onPicked: (index, value) => root.set("length", String(value))
            }
            Dropdown {
                width: (parent.width - parent.spacing) / 2
                name: "Shape"
                model: [{ value: "", label: "Any shape" }].concat(root.presets.map(function (preset) { return { value: preset.id, label: preset.label } }))
                selection: 1 + root.presets.findIndex(function (preset) { return preset.id === root.brief.aspect })
                onPicked: (index, value) => root.set("aspect", value)
            }
        }
        Heading { text: "A video you like" }
        Hint { text: root.videos.length > 0 ? "The agent measures how fast it is cut, how long its shots are and how loud it is, on this device, and works towards that. It does not use its pictures or its music."
                                            : "Add a video you like to the project, then choose it here." }
        Dropdown {
            visible: root.videos.length > 0
            width: parent.width
            name: "A video you like"
            model: [{ value: 0, label: "None" }].concat(root.videos.map(function (file) { return { value: file.id, label: file.name } }))
            selection: 1 + root.videos.findIndex(function (file) { return file.id === root.brief.reference })
            onPicked: (index, value) => root.set("reference", value)
        }
        Heading { text: "Must be in it" }
        TextList {
            width: parent.width
            name: "what must be in it"
            placeholder: "The logo at the end"
            items: root.brief.must_include || []
            onAdded: text => root.set("must_include", items.concat([text]))
            onRemoved: index => root.set("must_include", root.without(items, index))
        }
        Heading { text: "Must not be in it" }
        TextList {
            width: parent.width
            name: "what must not be in it"
            placeholder: "Faces of children"
            items: root.brief.must_avoid || []
            onAdded: text => root.set("must_avoid", items.concat([text]))
            onRemoved: index => root.set("must_avoid", root.without(items, index))
        }
        Heading { text: "Style of this project" }
        TextList {
            width: parent.width
            name: "the style of this project"
            placeholder: "Yellow captions"
            items: root.brief.notes || []
            onAdded: text => root.set("notes", items.concat([text]))
            onRemoved: index => root.set("notes", root.without(items, index))
        }

        Heading { text: "Your taste, in every project" }
        Hint { text: "Kept on this device and sent with every new conversation. The agent can propose one, and only you keep it." }
        TextList {
            width: parent.width
            name: "your taste"
            placeholder: "No music under speech"
            items: root.notes
            onAdded: text => root.run("add_note", { text: text })
            onRemoved: index => root.run("delete_note", { index: index })
            onSwitched: (index, on) => root.run("switch_note", { index: index, on: on })
        }
        Btn {
            visible: root.notes.length > 1
            text: "Delete all of them"
            variant: "destructive"
            onActivated: root.run("delete_notes", {})
        }
    }
}
