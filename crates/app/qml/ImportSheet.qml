import QtQuick

// The phone's Import choice: the photo library or gallery, or the device's files. The owner opens
// the matching native picker. Signals: photosRequested(), filesRequested().
BottomSheet {
    id: root
    signal photosRequested
    signal filesRequested

    title: "Import media"
    autoHeight: true

    Column {
        width: parent.width
        topPadding: Theme.space1
        bottomPadding: Theme.space3
        ActionRow {
            x: Theme.space2
            width: parent.width - 2 * Theme.space2
            icon: "images"
            title: "Photos & videos"
            subtitle: "From your photo library"
            onActivated: {
                root.close()
                root.photosRequested()
            }
        }
        ActionRow {
            x: Theme.space2
            width: parent.width - 2 * Theme.space2
            icon: "folder-open"
            title: "Files"
            subtitle: "From this device or a cloud drive"
            onActivated: {
                root.close()
                root.filesRequested()
            }
        }
    }
}
