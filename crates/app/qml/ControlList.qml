import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// What of a graphic or an HTML scene can be changed by name, a line each.
// Properties: controls ([{name, kind, value, min, max, options}]), kit, pictures ([{id, name}]),
//   needsPicture (there is no choice of none). Signal: edited(name, value).
ColumnLayout {
    id: root
    property var controls: []
    property var kit: null
    property var pictures: []
    property bool needsPicture: false
    signal edited(string name, var value)
    spacing: Theme.space2

    readonly property var pictureChoices: (needsPicture ? [] : [{ value: null, label: qsTr("No picture") }]).concat(pictures.map(function (picture) {
        return { value: Number(picture.id), label: picture.name }
    }))
    function _indexOf(list, value) {
        for (var i = 0; i < list.length; i++)
            if (list[i].value === value)
                return i
        return -1
    }

    // Into the field of a text, with all of it selected.
    function focusOn(name) {
        for (var i = 0; i < lines.count; i++)
            if (lines.itemAt(i) && lines.itemAt(i).modelData.name === name && lines.itemAt(i).kind === "text")
                return lines.itemAt(i).focusText()
    }

    Repeater {
        id: lines
        model: root.controls
        delegate: ColumnLayout {
            id: control
            required property var modelData
            readonly property string kind: modelData.kind
            readonly property bool tall: kind === "list" || kind === "table"
            Layout.fillWidth: true
            spacing: Theme.space1
            function focusText() {
                words.forceActiveFocus()
                words.selectAll()
            }
            RowLayout {
                Layout.fillWidth: true
                Txt { text: control.modelData.name; muted: true; elide: Text.ElideRight; Layout.fillWidth: true }
                Field {
                    id: words
                    visible: control.kind === "text"
                    name: control.modelData.name
                    Layout.preferredWidth: Theme.space6 * 5
                    follows: control.kind === "text" ? String(control.modelData.value || "") : ""
                    onCommitted: text => root.edited(control.modelData.name, text)
                }
                NumberField {
                    visible: control.kind === "number"
                    name: control.modelData.name
                    from: control.kind === "number" ? control.modelData.min : 0
                    to: control.kind === "number" ? control.modelData.max : 1
                    follows: control.kind === "number" ? control.modelData.value : 0
                    onEdited: value => root.edited(control.modelData.name, value)
                }
                ColorField {
                    visible: control.kind === "color"
                    name: control.modelData.name
                    kit: root.kit
                    follows: control.kind === "color" ? String(control.modelData.value || "") : ""
                    onPicked: hex => root.edited(control.modelData.name, hex)
                }
                Toggle {
                    visible: control.kind === "toggle"
                    name: control.modelData.name
                    follows: control.modelData.value === true
                    onToggled: on => root.edited(control.modelData.name, on)
                }
                Dropdown {
                    visible: control.kind === "choice"
                    name: control.modelData.name
                    model: control.modelData.options || []
                    selection: (control.modelData.options || []).indexOf(control.modelData.value)
                    onPicked: (index, value) => root.edited(control.modelData.name, control.modelData.options[index])
                }
                Dropdown {
                    visible: control.kind === "image"
                    name: control.modelData.name
                    model: root.pictureChoices
                    selection: root._indexOf(root.pictureChoices, control.modelData.value)
                    onPicked: (index, value) => root.edited(control.modelData.name, root.pictureChoices[index].value)
                }
            }
            TextBox {
                visible: control.tall
                Layout.fillWidth: true
                name: control.modelData.name
                wrapMode: control.kind === "table" ? TextArea.NoWrap : TextArea.Wrap
                font.family: control.kind === "table" ? Theme.monoFamily : Theme.fontFamily
                follows: !control.tall ? "" : control.kind === "list" ? (control.modelData.value || []).join("\n") : String(control.modelData.value || "")
                onCommitted: text => root.edited(control.modelData.name, control.kind === "list" ? text.split("\n") : text)
            }
        }
    }
}
