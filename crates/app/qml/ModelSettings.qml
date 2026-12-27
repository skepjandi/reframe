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
            ModelEntry {
                required property var modelData
                width: parent.width
                model: modelData
                canDownload: root.models.can_download
                act: root.act
                onLinkRequested: address => root.linkRequested(address)
            }
        }
    }
}
