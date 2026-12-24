import QtQuick
import QtQuick.Dialogs

// The skills an agent can read: the list with a switch for each, the text of one, and the draft of a
// new, imported or changed one. A skill that came with the project is read before it is trusted.
// Properties: skills (the published JSON), problem, run (the assistant's action), canDraft.
Modal {
    id: root
    property var skills: ({ list: [], refused: [], busy: false, draft: null })
    property var problem: null
    property var run: function (action, args) { return ({ ok: false }) }
    property bool canDraft: false
    // the one that is shown, with its text; null for the list
    property var shown: null
    readonly property var draft: skills.draft || null
    readonly property bool listing: draft === null && shown === null
    readonly property var sources: ({ "mine": "Yours", "project": "From this project", "built-in": "Part of reframe", "shared": "Shared with other agents" })

    title: draft !== null ? (draft.edits ? "Change your skill" : "New skill") : (shown !== null ? shown.name : "Skills")
    acceptText: listing ? "Done" : (draft !== null ? "Save" : (shown.state === "untrusted" ? "Let the agent follow it" : "Back"))
    rejectText: draft !== null || (shown !== null && shown.state === "untrusted") ? "Cancel" : ""
    onAccepted: {
        if (draft !== null) {
            save(false)
            open()
        } else if (shown !== null) {
            if (shown.state === "untrusted")
                run("trust_skill", { id: shown.id, digest: shown.digest })
            shown = null
            open()
        }
    }
    onRejected: {
        if (draft !== null) {
            run("drop_draft", {})
            open()
        } else if (shown !== null) {
            shown = null
            open()
        }
    }
    function save(replace) {
        replaces.visible = false
        var result = run("save_skill", { text: editor.text, replace: replace })
        replaces.visible = !result.ok && !replace && /already/.test(result.error)
    }
    function read(skill) {
        var result = run("show_skill", { id: skill.id })
        if (result.ok)
            shown = Object.assign({}, skill, result.result)
    }

    Column {
        x: Theme.space4
        width: parent.width - 2 * Theme.space4
        spacing: Theme.space2

        // ---- the list
        Txt {
            visible: root.listing
            width: parent.width
            text: "A skill is a text that tells the agent how to do one kind of work. It reads one when it fits, or when you start a message with its name, such as /rough-cut."
            muted: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Repeater {
            model: root.listing ? root.skills.list : []
            Item {
                id: row
                required property var modelData
                readonly property bool untrusted: modelData.state === "untrusted"
                width: parent.width
                height: Math.max(about.implicitHeight + Theme.space2, Theme.controlHeight + Theme.space2)
                Column {
                    id: about
                    anchors.left: parent.left
                    anchors.right: more.left
                    anchors.rightMargin: Theme.space2
                    anchors.verticalCenter: parent.verticalCenter
                    Txt { width: parent.width; text: row.modelData.name; textFormat: Text.PlainText; font.weight: Font.Medium }
                    Txt {
                        width: parent.width
                        text: root.sources[row.modelData.source] + (row.untrusted ? ". Read it before the agent does" : ". " + row.modelData.description)
                        textFormat: Text.PlainText
                        muted: true
                        small: true
                        wrapMode: Text.WordWrap
                        maximumLineCount: 2
                    }
                }
                Row {
                    id: more
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: Theme.space1
                    IconBtn { icon: "eye"; name: "Read " + row.modelData.name; onActivated: root.read(row.modelData) }
                    IconBtn { visible: row.modelData.source === "mine"; icon: "pencil"; name: "Change " + row.modelData.name; onActivated: root.run("edit_skill", { id: row.modelData.id }) }
                    IconBtn { visible: row.modelData.source === "mine"; icon: "trash"; name: "Delete " + row.modelData.name; onActivated: root.run("delete_skill", { id: row.modelData.id }) }
                    Toggle {
                        visible: !row.untrusted
                        name: "Use " + row.modelData.name
                        follows: row.modelData.state === "on"
                        onToggled: on => root.run("switch_skill", { id: row.modelData.id, on: on })
                    }
                }
            }
        }
        Repeater {
            model: root.listing ? root.skills.refused : []
            Txt {
                required property var modelData
                width: parent.width
                text: modelData.folder + " cannot be used: " + modelData.reason
                textFormat: Text.PlainText
                color: Theme.danger
                small: true
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
            }
        }
        Flow {
            visible: root.listing
            width: parent.width
            spacing: Theme.gap
            Btn { text: "Write a skill"; icon: "plus"; onActivated: root.run("new_skill", {}) }
            Btn {
                text: "Save this conversation as a skill"
                enabled: root.canDraft && !root.skills.busy
                onActivated: root.run("draft_skill", {})
            }
            Btn { visible: !Theme.touch; text: "Import a file"; onActivated: picker.open() }
        }
        Row {
            visible: root.listing
            width: parent.width
            spacing: Theme.gap
            Field {
                id: address
                width: parent.width - load.width - parent.spacing
                name: "Address of a skill"
                placeholder: "Or paste the https address of a SKILL.md"
                onAccepted: load.activate()
            }
            Btn {
                id: load
                text: root.skills.busy ? "Loading" : "Load"
                enabled: !root.skills.busy && address.text.trim() !== ""
                onActivated: {
                    root.run("import_skill", { address: address.text.trim() })
                    address.text = ""
                }
            }
        }
        Txt {
            visible: root.listing && !!root.problem
            width: parent.width
            text: "It did not work: " + root.problem
            textFormat: Text.PlainText
            color: Theme.danger
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }

        // ---- one skill
        Txt {
            visible: root.shown !== null && root.shown.state === "untrusted"
            width: parent.width
            text: "This came with the project, so somebody else may have written it. The agent will do what it says. If the text changes, you are asked again."
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Repeater {
            model: root.shown === null ? [] : [{ path: "", text: root.shown.text }].concat(root.shown.files)
            ChatCode {
                required property var modelData
                width: parent.width
                title: modelData.path
                text: modelData.text
            }
        }

        // ---- a draft
        Txt {
            visible: root.draft !== null
            width: parent.width
            text: "Read it before you save it: the agent will do what it says." + (root.draft !== null && root.draft.files.length > 0 ? " It brings " + root.draft.files.join(", ") + "." : "")
            muted: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Rectangle {
            visible: root.draft !== null
            width: parent.width
            height: Theme.rowTall * 5
            radius: Theme.radiusSmall
            color: Theme.field
            border.width: editor.activeFocus ? Theme.focusWidth : Theme.borderWidth
            border.color: editor.activeFocus ? Theme.accent : Theme.outline
            Flickable {
                id: page
                anchors.fill: parent
                anchors.margins: Theme.space2
                contentHeight: editor.implicitHeight
                clip: true
                boundsBehavior: Flickable.StopAtBounds
                TextEdit {
                    id: editor
                    width: page.width
                    height: Math.max(implicitHeight, page.height)
                    text: root.draft !== null ? root.draft.text : ""
                    textFormat: TextEdit.PlainText
                    wrapMode: TextEdit.Wrap
                    selectByMouse: true
                    activeFocusOnTab: true
                    color: Theme.text
                    selectionColor: Theme.accent
                    selectedTextColor: Theme.textOnAccent
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.fontSizeMono
                    Accessible.role: Accessible.EditableText
                    Accessible.name: "Text of the skill"
                    // Enter belongs to the text here, not to the dialog's button.
                    Keys.onReturnPressed: event => { insert(cursorPosition, "\n"); event.accepted = true }
                    onCursorRectangleChanged: {
                        var r = cursorRectangle
                        if (r.y < page.contentY) page.contentY = r.y
                        else if (r.y + r.height > page.contentY + page.height) page.contentY = r.y + r.height - page.height
                    }
                }
            }
        }
        Btn {
            id: replaces
            visible: false
            text: "Replace the skill of this name"
            variant: "destructive"
            onActivated: root.save(true)
        }
    }
    FileDialog {
        id: picker
        title: "Import a skill"
        nameFilters: ["Skills (*.md)"]
        onAccepted: root.run("import_skill", { path: String(selectedFile) })
    }
}
