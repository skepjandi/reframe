import QtQuick

// The models that work on this device: what each is for, its size, licence and source, with
// downloading, stopping and deleting. Properties: models (the published JSON), act (the session's
// action). Signal: linkRequested(address).
Modal {
    id: root
    property var models: ({ can_download: false, models: [] })
    property var act: function (action, args) { return ({ ok: false }) }
    signal linkRequested(string address)

    title: qsTr("On-device models")
    acceptText: qsTr("Done")
    rejectText: ""

    Column {
        x: Theme.space4
        width: parent.width - 2 * Theme.space4
        spacing: Theme.space4

        Txt {
            width: parent.width
            text: qsTr("These do their work on this device. Nothing of yours is sent. A download comes straight from the server named beside it.")
                  + (Theme.phone ? " " + qsTr("It uses mobile data when you are not on Wi-Fi.") : "")
            muted: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Repeater {
            model: root.models.models
            Column {
                id: entry
                required property var modelData
                readonly property bool busy: modelData.state === "running" || modelData.state === "waiting"
                width: parent.width
                spacing: Theme.space2

                Txt {
                    width: parent.width
                    text: entry.modelData.name
                    font.weight: Font.DemiBold
                    Accessible.role: Accessible.Heading
                }
                Txt {
                    width: parent.width
                    text: ModelText.purpose(entry.modelData) + " " + qsTr("%1 from %2, %3 licence.").arg(Format.megabytes(entry.modelData.bytes))
                                  .arg(entry.modelData.host).arg(entry.modelData.license)
                    muted: true
                    wrapMode: Text.WordWrap
                    elide: Text.ElideNone
                }
                Txt {
                    visible: !entry.busy && (entry.modelData.error !== undefined || entry.modelData.state === "damaged")
                    width: parent.width
                    text: entry.modelData.error !== undefined ? qsTr("The download failed: %1.").arg(Format.told(entry.modelData.error))
                                                              : qsTr("The file is damaged. Delete it and download it again.")
                    color: Theme.danger
                    wrapMode: Text.WordWrap
                    elide: Text.ElideNone
                }
                Progress {
                    visible: entry.busy
                    width: parent.width
                    label: entry.modelData.state === "waiting" ? qsTr("Waiting") : qsTr("Downloading")
                    indeterminate: entry.modelData.state === "waiting"
                    value: entry.modelData.done / Math.max(1, entry.modelData.bytes)
                    cancellable: true
                    onCanceled: root.act("cancel_download", { model: entry.modelData.id })
                }
                Flow {
                    visible: !entry.busy
                    width: parent.width
                    spacing: Theme.gap
                    Btn {
                        visible: root.models.can_download && (entry.modelData.state === "missing" || entry.modelData.state === "failed")
                        text: qsTr("Download")
                        name: qsTr("Download %1").arg(entry.modelData.name)
                        icon: "download"
                        onActivated: root.act("download_models", { models: [entry.modelData.id], bytes: entry.modelData.bytes, hosts: [entry.modelData.host] })
                    }
                    Btn {
                        visible: entry.modelData.state === "installed" || entry.modelData.state === "damaged"
                        text: qsTr("Delete")
                        name: qsTr("Delete %1").arg(entry.modelData.name)
                        icon: "trash"
                        onActivated: root.act("delete_model", { model: entry.modelData.id })
                    }
                    Btn {
                        text: qsTr("Licence")
                        name: qsTr("Licence of %1").arg(entry.modelData.name)
                        icon: "external-link"
                        variant: "ghost"
                        onActivated: root.linkRequested(entry.modelData.license_url)
                    }
                }
            }
        }
    }
}
