pragma Singleton
import QtQuick

// Design tokens. The direction (graphite ground, one signal-lime accent, track colors that carry
// meaning) is recorded in docs/wiki/design-system.md; change it there first.
QtObject {
    readonly property color ground: "#0f1012"
    readonly property color panel: "#16171a"
    readonly property color raised: "#1d1e22"
    readonly property color field: "#121316"
    readonly property color border: "#2a2b30"
    readonly property color text: "#ecebe7"
    readonly property color muted: "#8a8a90"
    readonly property color accent: "#c8f046"
    readonly property color textOnAccent: "#10120a"
    readonly property color playhead: "#ff5d4a"
    readonly property color danger: "#ff6b6b"
    readonly property color success: "#7ed39a"

    // clip colors by what the clip is, so a timeline reads at a glance
    readonly property color clipVideo: "#3a4766"
    readonly property color clipOverlay: "#5b3f66"
    readonly property color clipAudio: "#2c5a52"

    readonly property int radius: 8
    readonly property int radiusSmall: 5
    readonly property int pad: 12
    readonly property int gap: 8
    readonly property int row: 32
    readonly property int trackHeight: 44
    readonly property real fontSize: 13
    readonly property real fontSizeSmall: 11
}
