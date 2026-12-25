import QtQuick
import org.reframe.app

// The interface in the test language, which marks and lengthens every text (cpp/language.cpp): nothing is left
// in English, everything fits, and from right to left the panels change sides while time does not.
QtObject {
    property var t
    // what is not text of the interface: names of the user's things, and numbers
    readonly property var given: ["Holiday cut", "Main", "Music", "A", "M"]

    function run() {
        ["desktop", "tablet", "phone"].forEach(function (layout) {
            translated(layout, "test")
            translated(layout, "test-rtl")
        })
        fallsBack()
        numbers()
        Language.choose("en")
        t.setClass("desktop")
    }
    function shell(w, h) {
        LayoutClass.windowWidth = w
        t.settle()
        var s = t.make('EditorShell { x: 0; y: 0; width: ' + w + '; height: ' + h + '; projectName: "Holiday cut"; canExport: true; canUndo: true;'
            + ' LayoutMirroring.enabled: Language.mirrored; LayoutMirroring.childrenInherit: true; stageEmpty: false; duration: 7056000000 }')
        s.tracks = [{ id: "v1", kind: "video", name: "Main", clips: [{ id: "A", start: 0, duration: 2 * Format.ticksPerSecond, label: "A", kind: "video" }] }]
        t.settle()
        return s
    }
    function seen() {
        return JSON.parse(t.drv.a11yScan())
    }
    function translated(layout, code) {
        var where = layout + ", " + code + ": "
        t.setClass(layout)
        Language.choose(code)
        t.settle()
        t.eq(Language.mirrored, code === "test-rtl", where + "reading direction")
        var width = layout === "desktop" ? 1280 : layout === "tablet" ? 960 : 420
        var s = shell(width, 820)
        var english = seen().filter(function (e) {
            return /[A-Za-z]{2}/.test(e.name) && e.name.indexOf("[") < 0
                   && !given.some(function (name) { return e.name.indexOf(name) >= 0 })
        })
        t.same(english.map(function (e) { return e.name }), [], where + "every control has a translated name")
        var outside = seen().filter(function (e) { return e.enabled && (e.x < -1 || e.x + e.width > width + 1) })
        t.same(outside.map(function (e) { return e.name }), [], where + "every control is inside the window")
        // time runs the same way in every language
        var clips = s.timeline.mapToItem(null, 0, 0)
        t.check(clips.x >= 0 && !s.timeline.LayoutMirroring.enabled, where + "the timeline is not mirrored")
        t.clear()
    }
    function numbers() {
        Format.point = ","
        t.eq(Format.number(1.5), "1,5", "decimals are written as in the region")
        t.eq(Format.parseNumber("1,5"), 1.5, "and read that way")
        t.eq(Format.parseNumber("1.5"), 1.5, "a point works too")
        Format.point = "."
    }
    function fallsBack() {
        Language.choose("xx")
        t.eq(Language.shown, "en", "an unknown language is English")
        t.check(!Language.mirrored, "and is read from left to right")
        t.check(Array.from(Language.known()).indexOf("en") === 0, "English can always be chosen")
        t.eq(Language.of("Gaussian blur", Language.shown), "Gaussian blur", "a name without a translation stays")
    }
}
