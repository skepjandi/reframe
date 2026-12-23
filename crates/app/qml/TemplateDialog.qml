import QtQuick

// Start from a template: choose one, put your words and media into its slots, and apply it. A
// template replaces everything on the timeline (one undo step), so the dialog says so.
// Properties: templates [{name, path, bundled, slots [{name, kind, text}]}], assets, hasClips.
// Signal: applied(path, fills).
Modal {
    id: root
    title: "Start from a template"
    acceptText: hasClips ? "Replace the timeline" : "Apply"
    destructive: hasClips
    acceptEnabled: templates.length > 0
    property var templates: []
    property var assets: []
    property bool hasClips: false
    property int current: 0
    property var fills: ({})
    readonly property var slots: templates.length > current ? templates[current].slots : []
    readonly property var media: assets.filter(function (a) { return a.kind === "video" || a.kind === "image" })
    signal applied(string path, var fills)

    function _fill(name, value) {
        var next = Object.assign({}, fills)
        if (value === null)
            delete next[name]
        else
            next[name] = value
        fills = next
    }
    onAboutToShow: { current = 0; fills = ({}) }
    onCurrentChanged: fills = ({})
    onAccepted: applied(templates[current].path, fills)

    Column {
        x: Theme.space4
        width: parent.width - 2 * Theme.space4
        spacing: Theme.space3
        Txt {
            visible: root.templates.length === 0
            width: parent.width
            text: "No templates were found."
            muted: true
        }
        Dropdown {
            visible: root.templates.length > 0
            width: parent.width
            name: "Template"
            model: root.templates.map(function (t) { return t.name })
            selection: root.current
            onPicked: index => root.current = index
        }
        Repeater {
            model: root.slots
            delegate: Column {
                id: slot
                required property var modelData
                width: parent.width
                spacing: Theme.space1
                Txt { text: Format.label(slot.modelData.name); muted: true; small: true; font.weight: Font.Medium }
                Field {
                    visible: slot.modelData.kind === "text"
                    width: parent.width
                    name: Format.label(slot.modelData.name)
                    text: slot.modelData.text
                    onEdited: t => root._fill(slot.modelData.name, { type: "text", text: t })
                }
                Dropdown {
                    visible: slot.modelData.kind === "media"
                    width: parent.width
                    enabled: root.media.length > 0
                    name: Format.label(slot.modelData.name)
                    placeholder: root.media.length > 0 ? "Keep the placeholder" : "Import media to fill this"
                    model: root.media.map(function (a) { return a.name })
                    onPicked: index => root._fill(slot.modelData.name, { type: "asset", asset: root.media[index].id })
                }
            }
        }
        Txt {
            visible: root.hasClips
            width: parent.width
            text: "Everything on the timeline now is replaced. Undo brings it back."
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
            small: true
            muted: true
        }
    }
}
