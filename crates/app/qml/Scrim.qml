import QtQuick

// The dimmed window behind a dialog or a sheet (`Overlay.modal: Scrim { }`). It is there as long as the
// dialog, and tells the window's frame that the top bar is covered.
Rectangle {
    color: Theme.scrim
    Component.onCompleted: WindowChrome.dialogs++
    Component.onDestruction: WindowChrome.dialogs--
}
