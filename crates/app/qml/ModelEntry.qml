import QtQuick

// One on-device model, or a set of files that work together: what it is for, its size, licence and
// server, with downloading, stopping and deleting. Properties: model (one entry of the published
// list), canDownload, act (the session's action). Signal: linkRequested(address).
Column {
    id: root
    property var model: ({ id: "", name: "", state: "missing", bytes: 0, done: 0, host: "", license: "", feature: "" })
    property bool canDownload: false
    property var act: function (action, args) { return ({ ok: false }) }
    signal linkRequested(string address)
    readonly property bool busy: model.state === "running" || model.state === "waiting"

    spacing: Theme.space2

    Txt {
        width: parent.width
        text: root.model.name
        font.weight: Font.DemiBold
        Accessible.role: Accessible.Heading
    }
    Txt {
        width: parent.width
        text: ModelText.purpose(root.model) + " " + qsTr("%1 from %2, %3 licence.").arg(Format.megabytes(root.model.bytes))
                      .arg(root.model.host).arg(root.model.license)
        muted: true
        wrapMode: Text.WordWrap
        elide: Text.ElideNone
    }
    Txt {
        visible: root.model.fits === false
        width: parent.width
        text: qsTr("This device has not enough memory for it: it needs %1.").arg(Format.megabytes(root.model.memory || 0))
        color: Theme.danger
        wrapMode: Text.WordWrap
        elide: Text.ElideNone
    }
    Txt {
        visible: !root.busy && (root.model.error !== undefined || root.model.state === "damaged")
        width: parent.width
        text: root.model.error !== undefined ? qsTr("The download failed: %1.").arg(Format.told(root.model.error))
                                             : qsTr("The file is damaged. Delete it and download it again.")
        color: Theme.danger
        wrapMode: Text.WordWrap
        elide: Text.ElideNone
    }
    Progress {
        visible: root.busy
        width: parent.width
        label: root.model.state === "waiting" ? qsTr("Waiting") : qsTr("Downloading")
        indeterminate: root.model.state === "waiting"
        value: root.model.done / Math.max(1, root.model.bytes)
        cancellable: true
        onCanceled: root.act("cancel_download", { model: root.model.id })
    }
    Flow {
        visible: !root.busy
        width: parent.width
        spacing: Theme.gap
        Btn {
            visible: root.canDownload && root.model.fits !== false && !!root.model.offer
                     && (root.model.state === "missing" || root.model.state === "failed")
            text: qsTr("Download")
            name: qsTr("Download %1").arg(root.model.name)
            icon: "download"
            onActivated: root.act("download_models", { models: root.model.offer.models, bytes: root.model.offer.bytes, hosts: root.model.offer.hosts })
        }
        Btn {
            visible: root.model.state === "installed" || root.model.state === "damaged"
            text: qsTr("Delete")
            name: qsTr("Delete %1").arg(root.model.name)
            icon: "trash"
            onActivated: root.act("delete_model", { model: root.model.id })
        }
        Btn {
            text: qsTr("Licence")
            name: qsTr("Licence of %1").arg(root.model.name)
            icon: "external-link"
            variant: "ghost"
            onActivated: root.linkRequested(root.model.license_url)
        }
    }
}
