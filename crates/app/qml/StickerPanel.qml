import QtQuick
import QtQuick.Layouts

// Stickers: the ones included with reframe and the project's own images. Tapping one places it on an
// overlay track at the playhead.
// Properties: included [{key, name}], images [{id, name}], canFollow (a text or sticker is
//   selected). Signals: includedPicked(key), imagePicked(id), importRequested(), followRequested().
ColumnLayout {
    id: root
    property var included: []
    property var images: []
    property bool canFollow: false
    signal includedPicked(string key)
    signal imagePicked(string id)
    signal importRequested
    signal followRequested

    spacing: Theme.space2
    OptionGrid {
        visible: root.included.length + root.images.length > 0
        Layout.fillWidth: true
        Layout.fillHeight: true
        name: qsTr("Stickers")
        icon: "sticker"
        model: root.included.map(function (s) { return { id: "key:" + s.key, name: s.name, picture: "qrc:/qt/qml/org.reframe.app/assets/packs/" + s.key + ".png" } })
                .concat(root.images.map(function (a) { return { id: String(a.id), name: a.name, picture: a.poster || "" } }))
        onPicked: id => id.startsWith("key:") ? root.includedPicked(id.slice(4)) : root.imagePicked(id)
    }
    EmptyState {
        visible: root.included.length + root.images.length === 0
        Layout.fillWidth: true
        Layout.fillHeight: true
        icon: "sticker"
        title: qsTr("Use your own stickers")
        hint: qsTr("Import a transparent PNG to place it over your video.")
    }
    Btn {
        Layout.fillWidth: true
        text: qsTr("Follow what is under it")
        icon: "crosshair"
        name: qsTr("Make the selected sticker or text follow the motion under it")
        enabled: root.canFollow
        onActivated: root.followRequested()
    }
    Btn {
        Layout.fillWidth: true
        text: qsTr("Import image")
        icon: "plus"
        name: qsTr("Import sticker image")
        onActivated: root.importRequested()
    }
}
