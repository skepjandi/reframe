pragma Singleton
import QtQuick

// The frame of the desktop window, which the app draws itself: the top bar is the title bar.
//   macOS    the system's own close, minimize and zoom buttons lie on our bar (cpp/window_chrome_macos.mm)
//   Windows  the frame stays, only its caption is gone (cpp/window_chrome_windows.cpp); our buttons
//   Linux    no frame at all: our buttons, our border and edges to resize by
// Phones and tablets have no window frame, and everything here is 0 there.
// WindowFrame keeps fullScreen and nativeButtons up to date.
QtObject {
    // The self-test sets it to look at the other systems.
    property string os: Qt.platform.os
    readonly property bool mac: os === "osx"
    readonly property bool drawsButtons: os === "windows" || os === "linux"
    readonly property bool frameless: os === "linux"
    readonly property bool custom: mac || drawsButtons
    readonly property int flags: frameless ? Qt.Window | Qt.FramelessWindowHint | Qt.WindowMinMaxButtonsHint : Qt.Window

    property bool fullScreen: false
    property size nativeButtons: Qt.size(0, 0)
    // how many dialogs are open (Scrim)
    property int dialogs: 0

    // the bar's height, and the room its content leaves for the window's buttons
    readonly property bool shown: custom && !fullScreen
    readonly property real height: shown ? Math.max(Theme.titleBarHeight, nativeButtons.height) : 0
    readonly property real leftInset: shown && mac ? nativeButtons.width : 0
    readonly property real rightInset: shown && drawsButtons ? 3 * Theme.windowButtonWidth : 0

    function toggleMaximized(window) {
        if (window.visibility === Window.Maximized)
            window.showNormal()
        else
            window.showMaximized()
    }
}
