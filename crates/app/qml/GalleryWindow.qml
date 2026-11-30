import QtQuick
import QtQuick.Controls
import org.reframe.app

// The window of `reframe-app --gallery`.
ApplicationWindow {
    visible: true
    width: 1280
    height: 900
    color: Theme.ground
    title: "reframe component gallery"
    ComponentGallery { anchors.fill: parent }
}
