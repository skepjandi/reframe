import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// Templates: finished graphics to put into the project. The controls of the selected graphic can be
// changed here at any time, a graphic can be kept as a template, and a table makes many videos.
// Properties: templates ([{id, name, description, own}]), controls (of the selected graphic:
//   [{name, kind, value, fact, min, max, options}], or null when no graphic is selected), kit,
//   pictures ([{id, name}]), canBatch, exporting. Signals: addRequested(id),
//   controlEdited(name, value), detachRequested(), saveRequested(name), deleteRequested(id),
//   importRequested(), exportRequested(), tableRequested(), batchRequested().
ScrollArea {
    id: root
    name: qsTr("Templates")
    property var templates: []
    property var controls: null
    property var kit: null
    property var pictures: []
    property bool canBatch: false
    property bool exporting: false
    signal addRequested(string id)
    signal controlEdited(string name, var value)
    signal detachRequested
    signal saveRequested(string name)
    signal deleteRequested(string id)
    signal importRequested
    signal exportRequested
    signal tableRequested
    signal batchRequested

    ColumnLayout {
        width: root.width - (Theme.phone ? 0 : Theme.space3)
        spacing: Theme.space2

        ColumnLayout {
            visible: root.controls !== null
            Layout.fillWidth: true
            spacing: Theme.space2
            Txt { text: qsTr("The selected graphic"); font.weight: Font.Medium }
            ControlList {
                Layout.fillWidth: true
                controls: root.controls || []
                kit: root.kit
                pictures: root.pictures
                onEdited: (name, value) => root.controlEdited(name, value)
            }
            Txt {
                visible: root.controls !== null && root.controls.length === 0
                Layout.fillWidth: true
                wrapMode: Text.WordWrap
                muted: true
                small: true
                text: qsTr("A plain graphic. Keep it as a template to change its words from here.")
            }
            Flow {
                Layout.fillWidth: true
                spacing: Theme.space2
                Btn {
                    visible: root.controls !== null && root.controls.length > 0
                    text: qsTr("Detach")
                    icon: "unlink"
                    onActivated: root.detachRequested()
                }
                Btn { text: qsTr("Share as a file"); icon: "download"; onActivated: root.exportRequested() }
            }
            RowLayout {
                Layout.fillWidth: true
                Field {
                    id: nameField
                    Layout.fillWidth: true
                    name: qsTr("Name of the template")
                    placeholder: qsTr("Name of the template")
                    onAccepted: saveButton.save()
                }
                Btn {
                    id: saveButton
                    function save() {
                        if (nameField.text.trim() === "")
                            return
                        root.saveRequested(nameField.text.trim())
                        nameField.text = ""
                    }
                    text: qsTr("Save as template")
                    icon: "save"
                    enabled: nameField.text.trim() !== ""
                    onActivated: save()
                }
            }
        }

        Txt { text: qsTr("Add"); font.weight: Font.Medium }
        Repeater {
            model: root.templates
            delegate: RowLayout {
                id: row
                required property var modelData
                Layout.fillWidth: true
                spacing: Theme.space1
                Interactive {
                    id: entry
                    name: qsTr("Add %1").arg(row.modelData.name)
                    Accessible.role: Accessible.Button
                    Accessible.name: name
                    Accessible.description: row.modelData.description
                    Layout.fillWidth: true
                    implicitHeight: labels.implicitHeight + 2 * Theme.space2
                    onActivated: root.addRequested(row.modelData.id)
                    Rectangle { anchors.fill: parent; radius: Theme.radiusSmall; color: entry.stateLayer }
                    Column {
                        id: labels
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.margins: Theme.space2
                        anchors.verticalCenter: parent.verticalCenter
                        Txt { width: parent.width; text: row.modelData.name; elide: Text.ElideRight }
                        Txt {
                            visible: text !== ""
                            width: parent.width
                            text: row.modelData.description
                            muted: true
                            small: true
                            wrapMode: Text.WordWrap
                        }
                    }
                }
                Btn {
                    visible: row.modelData.own
                    text: qsTr("Delete")
                    variant: "destructive"
                    onActivated: root.deleteRequested(row.modelData.id)
                }
            }
        }
        Btn { text: qsTr("Open a template file"); icon: "upload"; onActivated: root.importRequested() }

        Txt { text: qsTr("Many videos from a table"); font.weight: Font.Medium }
        Txt {
            Layout.fillWidth: true
            wrapMode: Text.WordWrap
            muted: true
            small: true
            text: qsTr("Save the table, add a row for every video, and choose it here. The project does not change. Choose the same folder again to go on where it stopped.")
        }
        Flow {
            Layout.fillWidth: true
            spacing: Theme.space2
            Btn { text: qsTr("Save the table"); icon: "download"; enabled: root.canBatch; onActivated: root.tableRequested() }
            Btn {
                text: qsTr("Make the videos")
                icon: "upload"
                variant: "primary"
                enabled: root.canBatch && !root.exporting
                onActivated: root.batchRequested()
            }
        }
    }
}
