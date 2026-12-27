import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// HTML scenes: ready ones to add, what of the selected one can be changed by name, and its code for
// those who want it. On a phone the code can only be read.
// Properties: pages ([{id, name, description}]), controls (of the selected scene, or null when none is
//   selected: ControlList), html, problem (why it is not shown, or ""), codeError (why the last code was
//   refused), kit, pictures, wanted (a text to type in). show(clip, {controls, html, problem}) shows another scene. Signals: addRequested(id), controlEdited(name, value), codeEdited(text),
//   importRequested(), pasteRequested(), saveRequested(), layersRequested().
ScrollArea {
    id: root
    name: qsTr("HTML scenes")
    property var pages: []
    property var controls: null
    property string html: ""
    property string problem: ""
    property string codeError: ""
    property var kit: null
    property var pictures: []
    signal addRequested(string id)
    signal controlEdited(string name, var value)
    signal codeEdited(string text)
    signal importRequested
    signal pasteRequested
    signal saveRequested
    signal layersRequested

    // The name of a text whose field is to be typed in. Empty again once it is.
    property string wanted: ""
    function _focusWanted() {
        if (wanted === "" || controls === null)
            return
        list.focusOn(wanted)
        wanted = ""
    }
    onWantedChanged: Qt.callLater(_focusWanted)
    onControlsChanged: Qt.callLater(_focusWanted)

    // Another scene, or this one after a change: the box shows it unless something is typed in it.
    property bool typed: false
    property string scene: ""
    function show(clip, told) {
        controls = told.controls
        problem = told.problem || ""
        if (scene !== clip)
            typed = false
        scene = clip
        html = told.html || ""
        if (!typed)
            showCode()
    }
    function showCode() {
        typed = false
        codeError = ""
        code.text = html
    }

    ColumnLayout {
        width: root.width - (Theme.phone ? 0 : Theme.space3)
        spacing: Theme.space2

        ColumnLayout {
            visible: root.controls !== null
            Layout.fillWidth: true
            spacing: Theme.space2
            Txt { text: qsTr("The selected scene"); font.weight: Font.Medium }
            Txt {
                visible: root.problem !== ""
                Layout.fillWidth: true
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
                color: Theme.danger
                text: qsTr("This scene is not shown: %1").arg(root.problem)
                textFormat: Text.PlainText
            }
            ControlList {
                id: list
                Layout.fillWidth: true
                controls: root.controls || []
                kit: root.kit
                pictures: root.pictures
                needsPicture: true
                onEdited: (name, value) => root.controlEdited(name, value)
            }
            Txt {
                visible: root.controls !== null && root.controls.length === 0 && root.problem === ""
                Layout.fillWidth: true
                wrapMode: Text.WordWrap
                muted: true
                small: true
                text: qsTr("Nothing in this scene has a name. In its code, data-control=\"Name\" on a text or a variable on :root adds one.")
            }
            Section {
                id: codePart
                Layout.fillWidth: true
                title: qsTr("Code")
                expanded: false
                Column {
                    width: parent.width
                    spacing: Theme.space2
                    TextArea {
                        id: code
                        width: parent.width
                        height: Math.min(Theme.rowTall * 10, Math.max(Theme.rowTall * 4, contentHeight + topPadding + bottomPadding))
                        readOnly: Theme.phone
                        Accessible.name: qsTr("Code of the scene")
                        wrapMode: TextArea.Wrap
                        clip: true
                        textFormat: TextEdit.PlainText
                        color: Theme.text
                        selectionColor: Theme.accent
                        selectedTextColor: Theme.textOnAccent
                        font.family: Theme.monoFamily
                        font.pixelSize: Theme.fontSize
                        background: Rectangle {
                            color: Theme.field
                            radius: Theme.radiusSmall
                            border.width: code.activeFocus ? Theme.focusWidth : Theme.borderWidth
                            border.color: code.activeFocus ? Theme.accent : Theme.outline
                        }
                        onTextChanged: if (activeFocus) root.typed = text !== root.html
                        Keys.onEscapePressed: focus = false
                    }
                    Txt {
                        visible: root.codeError !== ""
                        width: parent.width
                        wrapMode: Text.WordWrap
                        elide: Text.ElideNone
                        color: Theme.danger
                        text: root.codeError
                        textFormat: Text.PlainText
                    }
                    Flow {
                        visible: !Theme.phone
                        width: parent.width
                        spacing: Theme.space2
                        Btn {
                            text: qsTr("Use this code")
                            icon: "check"
                            variant: "primary"
                            enabled: root.typed
                            onActivated: root.codeEdited(code.text)
                        }
                        Btn { text: qsTr("Undo changes"); enabled: root.typed; onActivated: root.showCode() }
                    }
                }
            }
            Btn { text: qsTr("Save as HTML"); icon: "download"; onActivated: root.saveRequested() }
            Btn { text: qsTr("Turn into layers"); icon: "layers"; enabled: root.problem === ""; onActivated: root.layersRequested() }
            Txt {
                Layout.fillWidth: true
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
                muted: true
                small: true
                text: qsTr("Every box, word and picture becomes a layer you can move by hand. The scene then no longer makes room for longer words.")
            }
        }

        Txt { text: qsTr("Add"); font.weight: Font.Medium }
        Repeater {
            model: root.pages
            delegate: Interactive {
                id: entry
                required property var modelData
                name: qsTr("Add %1").arg(modelData.name)
                Accessible.role: Accessible.Button
                Accessible.name: name
                Accessible.description: modelData.description
                Layout.fillWidth: true
                implicitHeight: labels.implicitHeight + 2 * Theme.space2
                onActivated: root.addRequested(modelData.id)
                Rectangle { anchors.fill: parent; radius: Theme.radiusSmall; color: entry.stateLayer }
                Column {
                    id: labels
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.margins: Theme.space2
                    anchors.verticalCenter: parent.verticalCenter
                    Txt { width: parent.width; text: entry.modelData.name; elide: Text.ElideRight }
                    Txt { width: parent.width; text: entry.modelData.description; muted: true; small: true; wrapMode: Text.WordWrap }
                }
            }
        }
        Flow {
            Layout.fillWidth: true
            spacing: Theme.space2
            Btn { text: qsTr("Open an HTML file"); icon: "upload"; onActivated: root.importRequested() }
            Btn { text: qsTr("Paste HTML"); icon: "clipboard-paste"; onActivated: root.pasteRequested() }
        }
        Txt {
            Layout.fillWidth: true
            wrapMode: Text.WordWrap
            muted: true
            small: true
            text: qsTr("A ZIP file brings its pictures along. Programs in a page do not run, and nothing is loaded from the internet.")
        }
    }
}
