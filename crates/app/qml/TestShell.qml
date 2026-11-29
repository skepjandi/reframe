import QtQuick
import org.reframe.app

// The editor chrome across the three layout classes: arrangement, resizing between classes, slots,
// global keys, the bottom sheet on phones, accessibility and touch sizes.
QtObject {
    property var t
    readonly property real tps: Format.ticksPerSecond

    function run() {
        arrangement()
        resizing()
        slots()
        globalKeys()
        phoneSheet()
        phoneBounds()
        renameProject()
        stageStates()
        gallery()
    }
    function shell(w, h) {
        t.width = w
        LayoutClass.windowWidth = w
        t.settle()
        var s = t.make('EditorShell { x: 0; y: 0; width: ' + w + '; height: ' + h + '; projectName: "Holiday cut"; canExport: true; canUndo: true; aspect: 0.5625; stageEmpty: false;'
            + ' duration: 7056000000; property var log: [];'
            + ' onExportRequested: log.push("export"); onUndoRequested: log.push("undo"); onRedoRequested: log.push("redo");'
            + ' onImportRequested: log.push("import"); onRenameRequested: n => log.push(["rename", n]);'
            + ' onPlayToggled: p => log.push(["play", p]); onSeekRequested: v => log.push(["seek", v]); onToolPicked: id => log.push(["tool", id]) }')
        s.tracks = [{ id: "v1", kind: "video", name: "Main", clips: [{ id: "A", start: 0, duration: 2 * tps, label: "A" }] },
                    { id: "a1", kind: "audio", name: "Music", clips: [{ id: "M", start: 0, duration: 4 * tps, label: "M" }] }]
        t.settle()
        return s
    }
    function rectOf(item) {
        var p = item.mapToItem(null, 0, 0)
        return Qt.rect(p.x, p.y, item.width, item.height)
    }
    function names(s) {
        return JSON.parse(t.drv.a11yScan()).map(function (e) { return e.name })
    }

    function arrangement() {
        t.setClass("desktop")
        var s = shell(1280, 800)
        t.eq(s.layoutClass, "desktop", "desktop class")
        var tl = rectOf(s.timeline), pl = rectOf(s.player)
        t.check(tl.y > pl.y + pl.height - 2, "desktop: the timeline sits below the player")
        t.check(tl.width > 1000, "desktop: the timeline spans the width")
        var n = names(s)
        ;["Tools", "Export", "Play", "Previous frame", "Next frame", "Undo", "Split at playhead", "Snapping", "Timeline", "Player seek"].forEach(function (name) {
            t.check(n.some(function (x) { return x === name || x.indexOf(name) === 0 }), "desktop control present: " + name)
        })
        t.check(n.indexOf("Panel tabs") < 0, "desktop has no panel tabs")
        t.check(tl.height >= Theme.trackHeight * 2, "the timeline has room")
        t.check(tl.height > pl.height * 0.3, "timeline is the hero: " + tl.height + " vs player " + pl.height)
        t.clear()

        t.setClass("tablet")
        s = shell(960, 700)
        t.eq(s.layoutClass, "tablet", "tablet class")
        n = names(s)
        t.check(n.some(function (x) { return x.indexOf("Panel tabs") === 0 || x === "Details" }), "tablet: details become a tab")
        tl = rectOf(s.timeline)
        pl = rectOf(s.player)
        t.check(tl.y > pl.y, "tablet: timeline below the player")
        t.clear()

        t.setClass("phone")
        s = shell(420, 820)
        t.eq(s.layoutClass, "phone", "phone class")
        tl = rectOf(s.timeline)
        pl = rectOf(s.player)
        t.check(tl.y >= pl.y + pl.height - 2, "phone: player on top, timeline below")
        t.check(pl.width > 380, "phone: the player is full width")
        var rail = JSON.parse(t.drv.a11yScan()).filter(function (e) { return e.name === "Tools" })
        t.eq(rail.length, 1, "phone: one bottom toolbar")
        t.check(rail[0].width > 380 && rail[0].height >= 44, "phone: the toolbar is a wide strip at least 44 px tall")
        var small = JSON.parse(t.drv.a11yScan()).filter(function (e) { return e.enabled && (e.width < 44 || e.height < 44) })
        t.same(small.map(function (e) { return e.name }), [], "phone shell: every control is at least 44 px")
        var unnamed = JSON.parse(t.drv.a11yScan()).filter(function (e) { return e.name === "" })
        t.same(unnamed.map(function (e) { return e["class"] }), [], "phone shell: every control is named")
        t.clear()
        t.setClass("desktop")
    }

    function resizing() {
        t.setClass("desktop")
        var s = shell(1280, 800)
        s.timeline.select(["A"])
        var classes = [[960, "tablet"], [420, "phone"], [1280, "desktop"], [799, "phone"], [800, "tablet"], [1100, "desktop"]]
        for (var i = 0; i < classes.length; i++) {
            t.width = classes[i][0]
            LayoutClass.windowWidth = classes[i][0]
            s.width = classes[i][0]
            t.settle()
            t.eq(s.layoutClass, classes[i][1], "resized to " + classes[i][0])
            var tl = rectOf(s.timeline), pl = rectOf(s.player)
            t.check(tl.width > 0 && pl.width > 0 && tl.x >= 0 && tl.x + tl.width <= classes[i][0] + 1, "layout fits at " + classes[i][0])
        }
        t.same(s.timeline.selection, ["A"], "selection survives every layout change")
        t.check(s.timeline.tracks.length === 2, "tracks survive every layout change")
        t.clear()
        t.setClass("desktop")
    }

    function slots() {
        var s = shell(1280, 800)
        t.check(s.toolPanelSlot === null, "no panel until the host provides one")
        s.mediaSlot = t.component('Component { Rectangle { objectName: "media-slot"; color: "teal" } }', s)
        t.settle()
        t.check(s.toolPanelSlot !== null, "the media slot is the fallback tool panel")
        s.toolSlots = { text: t.component('Component { Rectangle { color: "purple" } }', s) }
        s.tool = "text"
        t.settle()
        t.check(s.toolPanelSlot === s.toolSlots.text, "a tool with its own slot uses it")
        t.eq(s.toolLabel("text"), "Text", "tool label")
        t.eq(s.toolLabel("zzz"), "", "unknown tool label")
        s.stageSlot = t.component('Component { Rectangle { color: "orange" } }', s)
        t.settle()
        t.clear()
    }

    function globalKeys() {
        var s = shell(1280, 800)
        s.forceActiveFocus()
        t.key(Qt.Key_Space)
        t.key(Qt.Key_Z, Qt.ControlModifier)
        t.key(Qt.Key_Z, Qt.ControlModifier | Qt.ShiftModifier)
        t.key(Qt.Key_E, Qt.ControlModifier)
        t.same(s.log, [["play", true], "undo", "redo", "export"], "global shortcuts")
        t.key(Qt.Key_Question, Qt.ShiftModifier, "?")
        t.settle()
        var n = names(s)
        t.check(n.indexOf("Close") >= 0, "? opens the shortcut sheet")
        t.key(Qt.Key_Escape)
        t.settle()
        s.log = []
        var exportBtn = findByName(s, "Export")
        t.click(t.at(exportBtn))
        t.same(s.log, ["export"], "Export button")
        s.canExport = false
        s.log = []
        t.click(t.at(exportBtn))
        t.same(s.log, [], "Export is disabled until the project can export")
        s.canExport = true
        var rail = findByName(s, "Text")
        t.click(t.at(rail))
        t.same(s.log, [["tool", "text"]], "picking a tool emits its selected id")
        t.eq(s.tool, "text", "tool is current")
        s.toasts.show("Saved", "success", "")
        t.settle()
        t.eq(s.toasts.count, 1, "the shell has toasts")
        t.clear()
    }

    function findByName(root, name) {
        var found = null
        function walk(it) {
            if (found) return
            if ((it.name === name || it.objectName === name) && it.visible && it.width > 0) {
                found = it
                return
            }
            for (var i = 0; i < it.children.length; i++) walk(it.children[i])
        }
        walk(root)
        return found
    }

    function phoneSheet() {
        t.setClass("phone")
        var s = shell(420, 820)
        var rail = findByName(s, "Media")
        t.check(rail !== null, "phone toolbar has Media")
        t.tap(t.at(rail))
        t.settle()
        var n = names(s)
        t.check(n.length > 0, "sheet opens without error")
        t.key(Qt.Key_Escape)
        t.settle()
        t.clear()
        t.setClass("desktop")
    }
    function phoneBounds() {
        var sizes = [[320, 667], [360, 800], [393, 852], [430, 932], [852, 393]]
        for (var i = 0; i < sizes.length; i++) {
            t.setClass("phone")
            var s = shell(sizes[i][0], sizes[i][1])
            t.eq(s.layoutClass, "phone", "phone class at " + sizes[i][0] + "x" + sizes[i][1])
            var bad = overflow(s, sizes[i][0], sizes[i][1])
            t.same(bad, [], "phone " + sizes[i][0] + "x" + sizes[i][1]
                        + ": every control is inside the window: " + bad.join("; "))
            t.clear()
        }
        t.setClass("desktop")
    }
    // Visible items whose rectangle leaves the window, skipping clipped subtrees: content that
    // scrolls in a Flickable may extend past the viewport; the viewport itself may not.
    function overflow(item, w, h) {
        var bad = []
        function walk(it) {
            if (!it.visible || !(it.width > 0) || !(it.height > 0))
                return
            var p = it.mapToItem(null, 0, 0)
            if (p.x < -1 || p.y < -1 || p.x + it.width > w + 1 || p.y + it.height > h + 1)
                bad.push(String(it).split("(")[0] + (it.name ? " [" + it.name + "]" : "")
                         + " at " + Math.round(p.x) + "," + Math.round(p.y)
                         + " " + Math.round(it.width) + "x" + Math.round(it.height))
            if (it.clip)
                return
            for (var i = 0; i < it.children.length; i++)
                walk(it.children[i])
        }
        walk(item)
        return bad
    }

    function renameProject() {
        t.setClass("desktop")
        var s = shell(1280, 800)
        var affordance = findByName(s, "Rename project")
        t.check(affordance !== null, "the project name is an editable affordance")
        t.click(t.at(affordance))
        t.pause()
        var n = names(s)
        t.check(n.indexOf("Project name") >= 0, "the rename dialog opens")
        t.check(n.indexOf("Rename") >= 0, "the rename dialog names its action")
        t.key(Qt.Key_End, 0, "")
        t.key(Qt.Key_2, 0, "2")
        t.key(Qt.Key_Return)
        t.settle()
        t.same(s.log, [["rename", "Holiday cut2"]], "renaming reaches the host with the typed name")
        t.clear()
    }

    function stageStates() {
        t.setClass("desktop")
        var s = shell(1280, 800)
        t.check(!s.stageEmpty, "the fixture shell has content")
        t.check(findByName(s, "Import media") === null, "no empty state while the stage has content")
        t.check(findByName(s, "Drag media here") === null, "no empty-timeline hint while clips exist")
        t.check(!s.timeline.empty, "the timeline has clips")
        s.stageEmpty = true
        s.tracks = [{ id: "v1", kind: "video", name: "Main", clips: [] },
                    { id: "a1", kind: "audio", name: "Music", clips: [] }]
        t.settle()
        t.check(findByName(s, "Import media") !== null, "the empty stage shows an import action")
        t.check(findByName(s, "Drag media here") !== null, "empty timeline shows the drag hint")
        t.check(s.timeline.empty, "the timeline is empty without clips")
        var importBtn = findByName(s, "Import media")
        t.click(t.at(importBtn))
        t.same(s.log, ["import"], "the stage Import button triggers the import action")
        t.clear()
    }

    function gallery() {
        t.setClass("desktop")
        var g = t.make('ComponentGallery { anchors.fill: parent }')
        t.settle()
        t.check(g.sectionCount >= 12, "the gallery shows its sections: " + g.sectionCount)
        var names1 = names(g)
        t.check(names1.length > 40, "the gallery has many controls: " + names1.length)
        t.same(JSON.parse(t.drv.a11yScan()).filter(function (e) { return e.name === "" }).map(function (e) { return e["class"] }), [],
               "every gallery control is named")
        t.clear()
    }
}
