pragma Singleton
import QtQuick

// The layout class of the window, from its width and the primary input. The switch is never on the
// OS: a small desktop window and a tablet behave the same (docs/wiki/design-system.md).
//   desktop  width >= 1100
//   tablet   width 800..1099 with a fine pointer ("compact desktop / tablet landscape")
//   phone    width < 800, or touch-primary below the desktop breakpoint
// `touch` (phone or touch-primary) selects the larger hit targets, row and track heights.
QtObject {
    id: root

    // The window keeps this up to date (EditorShell, the gallery and the self-test bind it).
    property real windowWidth: 1440
    // True on devices whose primary input is touch. The self-test flips it to test the touch class.
    property bool touchPrimary: Qt.platform.os === "ios" || Qt.platform.os === "android"

    // What the keyboard on the screen covers, from the bottom of the window.
    property real keyboardHeight: touchPrimary && Qt.inputMethod.visible ? Qt.inputMethod.keyboardRectangle.height : 0

    readonly property int breakpointDesktop: 1100
    readonly property int breakpointTablet: 800

    readonly property string name: {
        if (windowWidth < breakpointTablet || (touchPrimary && windowWidth < breakpointDesktop))
            return "phone"
        return windowWidth < breakpointDesktop ? "tablet" : "desktop"
    }
    readonly property bool phone: name === "phone"
    readonly property bool tablet: name === "tablet"
    readonly property bool desktop: name === "desktop"
    readonly property bool touch: phone || touchPrimary
}
