import QtQuick
import QtQuick.Layouts

// Stickers: Reframe ships none (nothing is bundled that it cannot redistribute), so a sticker is an
// image or clip from the media pool placed on an overlay track.
// Properties: canAdd (a pool item is chosen). Signals: addRequested(), importRequested().
ColumnLayout {
    id: root
    property bool canAdd: false
    signal addRequested
    signal importRequested

    spacing: Theme.space2
    EmptyState {
        Layout.fillWidth: true
        Layout.fillHeight: true
        icon: "sticker"
        title: "Use your own stickers"
        hint: "Pick an image from your media, or import a transparent PNG."
        Btn {
            text: "Import image"
            icon: "plus"
            name: "Import sticker image"
            onActivated: root.importRequested()
        }
    }
    Btn {
        Layout.fillWidth: true
        text: "Add selected media as sticker"
        icon: "sticker"
        name: "Add selected media as sticker"
        enabled: root.canAdd
        onActivated: root.addRequested()
    }
}
