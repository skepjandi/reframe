import QtQuick
import QtQuick.Controls

// Where the user writes: a field that grows to six lines, send, and stop while the agent works.
// Enter sends, Shift+Enter starts a new line; on a phone Enter starts a new line. A message sent
// while the agent works waits. Properties: working, ready, chips ([{kind, value}]), waiting
// ([{id, text}]). Signals: sent(text, without), stopped(), takenBack(id, text).
Column {
    id: root
    property bool working: false
    property bool ready: true
    property var chips: []
    property var waiting: []
    property var without: []
    // what can be started with /name: [{call, description}]
    property var skills: []
    readonly property var offered: {
        var typed = /^\/([a-z0-9\/-]*)$/.exec(input.text)
        if (!typed || !ready)
            return []
        return skills.filter(function (skill) { return skill.call.indexOf(typed[1]) >= 0 && skill.call !== typed[1] }).slice(0, 5)
    }
    function complete(skill) {
        input.text = "/" + skill.call + " "
        input.cursorPosition = input.length
        input.forceActiveFocus()
    }
    // speaking instead of typing: the session's {state, text, error, number}
    property bool canDictate: false
    property var dictation: ({ state: "idle" })
    readonly property bool listening: dictation.state === "listening"
    signal dictationToggled(bool on)
    signal dictationTaken
    onDictationChanged: {
        if (dictation.state !== "finished")
            return
        var before = input.text.slice(0, input.cursorPosition)
        if (dictation.text !== "")
            input.insert(input.cursorPosition, (before === "" || /\s$/.test(before) ? "" : " ") + dictation.text)
        dictationTaken()
    }
    // what the word at the cursor may name with @: [{token, kind, at}], asked from the host
    property var find: function (typed) { return [] }
    readonly property var named: {
        var typed = /(?:^|\s)@([^\s@#]*)$/.exec(input.text.slice(0, input.cursorPosition))
        return typed && ready ? find(typed[1]) : []
    }
    function mention(thing) {
        var at = input.text.slice(0, input.cursorPosition).lastIndexOf("@")
        input.remove(at, input.cursorPosition)
        input.insert(at, thing.token + " ")
        input.forceActiveFocus()
    }
    property alias text: input.text
    readonly property Item field: input
    readonly property bool canSend: ready && input.text.trim() !== ""
    signal sent(string text, var without)
    signal stopped
    signal mediaRequested
    signal takenBack(real id, string text)
    spacing: Theme.space2

    function send() {
        if (!canSend)
            return
        sent(input.text.trim(), without)
        input.text = ""
        without = []
    }

    Repeater {
        model: root.waiting
        Item {
            id: queued
            required property var modelData
            width: root.width
            height: Theme.controlHeight
            Txt {
                anchors.left: parent.left
                anchors.right: back.left
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("Waits: %1").arg(queued.modelData.text)
                textFormat: Text.PlainText
                muted: true
            }
            IconBtn {
                id: back
                anchors.right: parent.right
                icon: "pencil"
                name: qsTr("Take this message back and change it")
                onActivated: root.takenBack(queued.modelData.id, queued.modelData.text)
            }
        }
    }
    Column {
        width: parent.width
        visible: root.offered.length > 0
        Accessible.role: Accessible.List
        Accessible.name: qsTr("Skills")
        Repeater {
            model: root.offered
            ActionRow {
                required property var modelData
                width: root.width
                title: "/" + modelData.call
                subtitle: modelData.description
                chevron: false
                onActivated: root.complete(modelData)
            }
        }
    }
    Column {
        width: parent.width
        visible: root.named.length > 0
        Accessible.role: Accessible.List
        Accessible.name: qsTr("Things in the project")
        Repeater {
            model: root.named
            ActionRow {
                required property var modelData
                width: root.width
                title: modelData.token
                subtitle: ({ clip: qsTr("Clip"), media: qsTr("Media file"), track: qsTr("Track"), marker: qsTr("Marker"), note: qsTr("Note") })[modelData.kind]
                          + (modelData.at !== null ? " " + qsTr("at %1 s").arg(modelData.at) : "")
                chevron: false
                onActivated: root.mention(modelData)
            }
        }
    }
    Flow {
        width: parent.width
        spacing: Theme.space1
        visible: root.ready && root.chips.length > 0
        Repeater {
            model: root.chips
            Chip {
                required property var modelData
                readonly property bool omitted: root.without.indexOf(modelData.kind) >= 0
                text: ({ selection: qsTr("Selection"), playhead: qsTr("Playhead"), changes: qsTr("Your changes") })[modelData.kind] + " " + modelData.value
                selected: !omitted
                onActivated: root.without = omitted ? root.without.filter(function (kind) { return kind !== modelData.kind })
                                                 : root.without.concat([modelData.kind])
            }
        }
    }
    Rectangle {
        width: parent.width
        height: Math.max(Theme.controlHeight + Theme.space2, scroll.height + 2 * Theme.space2)
        radius: Theme.radius
        color: Theme.field
        border.width: input.activeFocus ? Theme.focusWidth : Theme.borderWidth
        border.color: input.activeFocus ? Theme.accent : Theme.outline
        TapHandler { onTapped: input.forceActiveFocus() }
        Flickable {
            id: scroll
            readonly property real line: metrics.height
            x: Theme.space3
            anchors.verticalCenter: parent.verticalCenter
            width: buttons.x - x - Theme.space1
            height: Math.min(input.implicitHeight, line * 6)
            contentHeight: input.implicitHeight
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            ScrollBar.vertical: ThemedScrollBar {}
            FontMetrics { id: metrics; font: input.font }
            TextEdit {
                id: input
                width: scroll.width - (Theme.phone ? 0 : Theme.space3)
                enabled: root.ready
                activeFocusOnTab: true
                textFormat: TextEdit.PlainText
                wrapMode: TextEdit.Wrap
                selectByMouse: true
                color: Theme.text
                selectionColor: Theme.accent
                selectedTextColor: Theme.textOnAccent
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSize
                Accessible.role: Accessible.EditableText
                Accessible.name: qsTr("Message to the agent")
                onCursorRectangleChanged: {
                    var r = cursorRectangle
                    if (r.y < scroll.contentY) scroll.contentY = r.y
                    else if (r.y + r.height > scroll.contentY + scroll.height) scroll.contentY = r.y + r.height - scroll.height
                }
                Keys.onPressed: event => {
                    var enter = event.key === Qt.Key_Return || event.key === Qt.Key_Enter
                    if (enter && !Theme.phone && !(event.modifiers & Qt.ShiftModifier) && !inputMethodComposing) {
                        root.send()
                        event.accepted = true
                    } else if (event.key === Qt.Key_Tab && root.offered.length > 0) {
                        root.complete(root.offered[0])
                        event.accepted = true
                    } else if (event.key === Qt.Key_Tab && root.named.length > 0) {
                        root.mention(root.named[0])
                        event.accepted = true
                    } else if (event.key === Qt.Key_Escape && root.working) {
                        root.stopped()
                        event.accepted = true
                    }
                }
                Txt {
                    visible: input.text === "" && !input.preeditText
                    width: parent.width
                    text: root.listening ? qsTr("Listening") : root.dictation.state === "writing" ? qsTr("Writing down what you said")
                          : root.working ? qsTr("Add something for the agent") : qsTr("Say what you want to change")
                    muted: true
                    Accessible.ignored: true
                }
            }
        }
        Row {
            id: buttons
            anchors.right: parent.right
            anchors.rightMargin: Theme.space1
            anchors.bottom: parent.bottom
            anchors.bottomMargin: Theme.space1
            spacing: Theme.space1
            IconBtn {
                icon: "paperclip"
                name: qsTr("Add media to the project")
                round: true
                onActivated: root.mediaRequested()
            }
            IconBtn {
                visible: root.canDictate
                icon: "mic"
                name: root.listening ? qsTr("Stop listening") : qsTr("Speak instead of typing")
                round: true
                checkable: true
                follows: root.listening
                enabled: root.ready && root.dictation.state !== "writing"
                onToggled: on => root.dictationToggled(on)
            }
            IconBtn {
                visible: root.working
                icon: "square"
                name: qsTr("Stop the agent")
                round: true
                filled: true
                onActivated: root.stopped()
            }
            IconBtn {
                icon: "arrow-up"
                name: root.working ? qsTr("Send when the agent can read it") : qsTr("Send")
                round: true
                filled: true
                enabled: root.canSend
                iconColor: root.canSend ? Theme.accent : Theme.muted
                onActivated: root.send()
            }
        }
    }
}
