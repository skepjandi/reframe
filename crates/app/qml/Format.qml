pragma Singleton
import QtQuick
import org.reframe.app

// Time and number formatting shared by the controls. Project time is integer ticks (705,600,000
// per second, the same constant as `reframe_core::Ticks`); only display code turns it into text.
QtObject {
    readonly property real ticksPerSecond: 705600000

    function ticksPerFrame(fpsNum, fpsDen) {
        return Math.round(ticksPerSecond * fpsDen / fpsNum)
    }
    function secondsToTicks(seconds) {
        return Math.round(seconds * ticksPerSecond)
    }
    function ticksToSeconds(ticks) {
        return ticks / ticksPerSecond
    }
    // Whole frames contained in `ticks` (floor, never negative).
    function ticksToFrames(ticks, fpsNum, fpsDen) {
        if (!(ticks > 0) || !isFinite(ticks) || !(fpsNum > 0) || !(fpsDen > 0))
            return 0
        return Math.floor(ticks * fpsNum / (ticksPerSecond * fpsDen) + 1e-9)
    }
    function framesToTicks(frames, fpsNum, fpsDen) {
        return Math.round(frames * ticksPerSecond * fpsDen / fpsNum)
    }
    // Non-drop-frame timecode HH:MM:SS:FF on the rounded-up frame rate (29.97 counts 30).
    function timecode(ticks, fpsNum, fpsDen) {
        if (!(fpsNum > 0) || !(fpsDen > 0))
            return "00:00:00:00"
        var base = Math.ceil(fpsNum / fpsDen)
        var total = ticksToFrames(ticks, fpsNum, fpsDen)
        var ff = total % base
        var secs = Math.floor(total / base)
        return pad(Math.floor(secs / 3600)) + ":" + pad(Math.floor(secs / 60) % 60) + ":"
                + pad(secs % 60) + ":" + pad(ff)
    }
    // Inverse of `timecode`; -1 when the text is not HH:MM:SS:FF (or shorter, from the right).
    function parseTimecode(text, fpsNum, fpsDen) {
        var parts = String(text).trim().split(":")
        if (parts.length < 1 || parts.length > 4 || !(fpsNum > 0) || !(fpsDen > 0))
            return -1
        var n = []
        for (var i = 0; i < parts.length; i++) {
            if (!/^\d+$/.test(parts[i]))
                return -1
            n.push(parseInt(parts[i], 10))
        }
        while (n.length < 4)
            n.unshift(0)
        var base = Math.ceil(fpsNum / fpsDen)
        if (n[3] >= base || n[2] >= 60 || n[1] >= 60)
            return -1
        var frames = ((n[0] * 3600 + n[1] * 60 + n[2]) * base) + n[3]
        return framesToTicks(frames, fpsNum, fpsDen)
    }
    // "1:05" or "1:02:03" style duration for labels.
    function duration(ticks) {
        var s = Math.max(0, Math.round(ticksToSeconds(ticks)))
        var h = Math.floor(s / 3600), m = Math.floor(s / 60) % 60
        return h > 0 ? h + ":" + pad(m) + ":" + pad(s % 60) : m + ":" + pad(s % 60)
    }
    // Sizes of files, in millions of bytes as stores and systems count them.
    function megabytes(bytes) {
        return bytes < 1e6 ? qsTr("less than 1 MB") : bytes < 1e9 ? qsTr("%1 MB").arg(Math.round(bytes / 1e6))
                : qsTr("%1 GB").arg(number(Math.round(bytes / 1e8) / 10))
    }
    function pad(n) {
        return n < 10 ? "0" + n : String(n)
    }
    // `color_dodge` -> "Color dodge": a registry id shown as a label.
    function label(id) {
        var text = String(id).replace(/_/g, " ").replace(/\bcolor\b/g, "colour")
        return Language.of(text.charAt(0).toUpperCase() + text.slice(1), Language.shown)
    }
    // A file's path as a URL, "" for none.
    function fileUrl(path) {
        if (!path)
            return ""
        var slashed = path.replace(/^\\\\\?\\/, "").replace(/\\/g, "/") // "\\?\" is how Windows says a full path
        return "file://" + (slashed.startsWith("/") ? "" : "/") + encodeURI(slashed).replace(/[?#]/g, encodeURIComponent)
    }
    // The place of a handle on a box, in words.
    readonly property var _sides: ({ "top-left": qsTr("top left"), top: qsTr("top"), "top-right": qsTr("top right"), right: qsTr("right"),
        "bottom-right": qsTr("bottom right"), bottom: qsTr("bottom"), "bottom-left": qsTr("bottom left"), left: qsTr("left") })
    function side(id) {
        return _sides[id] || id
    }
    // What Rust said, in the language of the interface.
    function told(text) {
        if (!text)
            return ""
        // an id of ours in front says nothing to the user, and a file keeps its name
        var translated = Language.of(text, Language.shown).replace(/^\d+: /, "")
        if (/^\S+\.[A-Za-z0-9]{2,5}\b/.test(translated))
            return translated
        return translated.charAt(0).toUpperCase() + translated.slice(1)
    }
    // A number for a text field: no trailing zeros, no float noise.
    function number(v) {
        return local(Number(Number(v).toFixed(3)))
    }
    // The sign before decimals as the user's region writes it. Timecode and the ruler are the same everywhere.
    property string point: Qt.locale().decimalPoint
    function local(number) {
        return String(number).replace(".", point)
    }
    // The number typed into a field (a point and a comma work everywhere), or NaN.
    function parseNumber(text) {
        var t = String(text).trim().replace(point, ".").replace(",", ".")
        return /^[+-]?(\d+\.?\d*|\.\d+)$/.test(t) ? Number(t) : NaN
    }
    function clamp(v, lo, hi) {
        return Math.min(hi, Math.max(lo, v))
    }
    // "#rrggbb" for a color (alpha is carried separately by the callers that need it).
    function hex(c) {
        function h(v) { return pad2(Math.round(v * 255)) }
        function pad2(n) { var s = n.toString(16); return s.length < 2 ? "0" + s : s }
        return "#" + h(c.r) + h(c.g) + h(c.b)
    }
    // "#rrggbbaa", the form the project uses when transparency matters.
    function hexAlpha(c) {
        var a = Math.round(c.a * 255).toString(16)
        return hex(c) + (a.length < 2 ? "0" + a : a)
    }
    // The project's "#rrggbb[aa]" as a color. Not Qt.color(): that reads eight digits as "#aarrggbb". A role of the brand kit
    // may stand after it: "#rrggbbaa accent".
    function projectColor(text, fallback) {
        var c = parseHex(String(text).split(" ")[0])
        return c !== null ? c : fallback
    }
    // Parses "#rgb", "#rrggbb[aa]" or "rrggbb[aa]"; returns null when invalid.
    function parseHex(text) {
        var t = String(text).trim().replace(/^#/, "")
        if (/^[0-9a-fA-F]{3}$/.test(t))
            t = t[0] + t[0] + t[1] + t[1] + t[2] + t[2]
        if (!/^([0-9a-fA-F]{6}|[0-9a-fA-F]{8})$/.test(t))
            return null
        return Qt.rgba(parseInt(t.substr(0, 2), 16) / 255, parseInt(t.substr(2, 2), 16) / 255,
                       parseInt(t.substr(4, 2), 16) / 255, t.length === 8 ? parseInt(t.substr(6, 2), 16) / 255 : 1)
    }
    // WCAG relative luminance and contrast ratio.
    function luminance(color) {
        var c = Qt.color(color)
        function lin(v) { return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4) }
        return 0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
    }
    function contrast(a, b) {
        var la = luminance(a), lb = luminance(b)
        return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05)
    }
    // "rgba(r, g, b, a)" for Canvas, which parses CSS color strings.
    function css(c) {
        return "rgba(" + Math.round(c.r * 255) + "," + Math.round(c.g * 255) + "," + Math.round(c.b * 255) + "," + c.a + ")"
    }
}
