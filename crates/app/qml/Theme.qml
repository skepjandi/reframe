pragma Singleton
import QtQuick

// Design tokens: the code form of DESIGN.md (change that file first). No other QML file may contain
// a literal color, font name or magic size; the self-test greps for hex literals, raw radii and raw
// control sizes.
QtObject {
    id: root

    // ---- color -------------------------------------------------------------------------------
    // Elevation is colour steps: ground < panel < raised < overlay; `field` is an inset, floating
    // surfaces get a 1 px border and, when modal, the scrim. Never a shadow.
    readonly property color ground: "#0f1012"
    readonly property color panel: "#16171a"
    readonly property color raised: "#1d1e22"
    readonly property color overlay: "#232428"
    readonly property color field: "#121316"
    readonly property color border: "#2a2b30"
    readonly property color outline: "#6a6b72"          // control boundary, >= 3:1 on panel and field
    readonly property color text: "#ecebe7"
    readonly property color muted: "#8a8a90"
    readonly property color accent: "#c8f046"
    readonly property color textOnAccent: "#10120a"
    readonly property color playhead: "#ff5d4a"
    readonly property color danger: "#ff6b6b"
    readonly property color success: "#7ed39a"
    readonly property color stage: "#000000"             // the player stage is pure black

    // clip colors by what the clip is
    readonly property color clipVideo: "#3a4766"
    readonly property color clipOverlay: "#5b3f66"
    readonly property color clipAudio: "#2c5a52"

    // derived: state layers and translucent fills (alpha only, no new hue)
    readonly property color hover: Qt.rgba(1, 1, 1, 0.07)
    readonly property color pressedFill: Qt.rgba(1, 1, 1, 0.13)
    readonly property color hoverOnAccent: Qt.rgba(0, 0, 0, 0.08)
    readonly property color pressedOnAccent: Qt.rgba(0, 0, 0, 0.18)
    readonly property color selectedFill: Qt.rgba(accent.r, accent.g, accent.b, 0.16)
    readonly property color scrim: Qt.rgba(0, 0, 0, 0.6)
    readonly property color safeArea: Qt.rgba(1, 1, 1, 0.55)
    readonly property color guideLine: accent
    readonly property color gridLine: Qt.rgba(0.5, 0.5, 0.5, 0.35)
    readonly property color transparent: "transparent"
    readonly property real disabledOpacity: 0.4
    readonly property int defaultCanvasBlurRadius: 20

    // ---- layout class ------------------------------------------------------------------------
    readonly property bool touch: LayoutClass.touch
    readonly property bool phone: LayoutClass.phone
    readonly property int breakpointDesktop: LayoutClass.breakpointDesktop
    readonly property int breakpointTablet: LayoutClass.breakpointTablet

    // ---- scale (8 px grid) -------------------------------------------------------------------
    readonly property int radius: 8
    readonly property int radiusSmall: 5
    readonly property int radiusSheet: 16               // phone sheets, cards and the docked panel
    readonly property int pad: 12
    readonly property int gap: 8
    readonly property int space1: 4
    readonly property int space2: 8
    readonly property int space3: 12
    readonly property int space4: 16
    readonly property int space5: 24
    readonly property int space6: 32
    readonly property int borderWidth: 1
    readonly property int focusWidth: 2
    // control heights: 28 compact in-row, 32 the desktop control, 40 the prominent one,
    // 44 the phone control and the touch floor the self-test asserts
    readonly property int controlCompact: 28
    readonly property int row: 32
    readonly property int controlProminent: 40
    readonly property int hitMinTouch: 44
    readonly property int rowTall: 56                  // phone list rows, sheet rows, toolbar cells
    readonly property int toolbarHeight: 64             // the phone's bottom toolbar
    readonly property int titleBarHeight: 48            // the top bar, which is the window's title bar
    readonly property int windowButtonWidth: 46         // minimize, maximize, close: as high as the bar
    readonly property int controlHeight: touch ? hitMinTouch : row
    readonly property int trackHeight: touch ? 56 : 44
    readonly property int iconSize: touch ? 24 : 20
    readonly property int iconSizeSmall: 16
    readonly property int iconSizeLarge: 24
    readonly property int toolRailWidth: touch ? 72 : 64
    readonly property int toolRailCollapsed: touch ? 56 : 48
    readonly property int sheetHandleHeight: 24
    readonly property int tooltipDelay: 500
    readonly property int toastDuration: 3500

    // ---- typography --------------------------------------------------------------------------
    // Roles (DESIGN.md): display = fontSizeLarge, title = fontSizeTitle, body = fontSize,
    // label = fontSizeSmall, timecode = fontSizeMono (tabular figures).
    readonly property string fontFamily: "Instrument Sans"
    readonly property string monoFamily: "JetBrains Mono"
    readonly property real fontSize: phone ? 15 : 13
    readonly property real fontSizeSmall: 11
    readonly property real fontSizeTitle: 15
    readonly property real fontSizeLarge: 20
    readonly property real fontSizeMono: phone ? 14 : 12

    // ---- motion ------------------------------------------------------------------------------
    // Off under the OS reduced-motion preference (Qt.styleHints.accessibility.motionPreference)
    // or when forced; never applied to drag, trim or scrub. The accessibility group is a
    // platform option (macOS provides it; the iOS theme does not), so an absent preference
    // means animations stay on.
    property bool forceReducedMotion: false
    readonly property bool reducedMotion: forceReducedMotion
            || (Qt.styleHints.accessibility ? Qt.styleHints.accessibility.motionPreference !== 0 : false)
    readonly property int durationFast: reducedMotion ? 0 : 120
    readonly property int durationMed: reducedMotion ? 0 : 160
    readonly property int durationSlow: reducedMotion ? 0 : 200
    readonly property int easing: Easing.OutCubic

    // ---- timeline ----------------------------------------------------------------------------
    readonly property int rulerHeight: touch ? 32 : 28
    readonly property int trackHeaderWidth: phone ? 48 : 176
    readonly property int trackGap: 4
    readonly property int clipHandleWidth: touch ? 20 : 8
    readonly property int playheadWidth: 2
    readonly property int snapThreshold: 8
    readonly property real minPixelsPerSecond: 2
    readonly property real maxPixelsPerSecond: 2400

    // ---- canvas ------------------------------------------------------------------------------
    readonly property int rulerWidth: 20
    readonly property int rulerStep: 64                 // at least this far between two numbers
    readonly property int guideReach: touch ? 24 : 8    // around a guide, to take hold of it
    readonly property real fontSizeRuler: 9

    // ---- bundled fonts -----------------------------------------------------------------------
    // Registered with Qt through FontLoader (the files are compiled into the binary).
    readonly property FontLoader _font0: FontLoader { source: "../assets/fonts/InstrumentSans-Regular.ttf" }
    readonly property FontLoader _font1: FontLoader { source: "../assets/fonts/InstrumentSans-Medium.ttf" }
    readonly property FontLoader _font2: FontLoader { source: "../assets/fonts/InstrumentSans-SemiBold.ttf" }
    readonly property FontLoader _font3: FontLoader { source: "../assets/fonts/InstrumentSans-Bold.ttf" }
    readonly property FontLoader _font4: FontLoader { source: "../assets/fonts/JetBrainsMono-Regular.ttf" }
    readonly property FontLoader _font5: FontLoader { source: "../assets/fonts/JetBrainsMono-Medium.ttf" }
    readonly property FontLoader _font6: FontLoader { source: "../assets/fonts/JetBrainsMono-Bold.ttf" }
    readonly property var fontLoaders: [_font0, _font1, _font2, _font3, _font4, _font5, _font6]
    // Number of bundled font files Qt has registered.
    readonly property int fontsLoaded: {
        var n = 0
        for (var i = 0; i < fontLoaders.length; i++)
            if (fontLoaders[i].status === FontLoader.Ready)
                n++
        return n
    }
}
