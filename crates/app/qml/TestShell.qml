import QtQuick
import QtQuick.Templates
import org.reframe.app

// The editor chrome across the three layout classes: arrangement, resizing between classes, slots,
// global keys, the phone's docked panel, toolbar, sheets and start page, accessibility and touch sizes.
QtObject {
    property var t
    readonly property real tps: Format.ticksPerSecond

    function run() {
        arrangement()
        groupedTools()
        groupTabLayouts()
        phoneGroupTabs()
        desktopBounds()
        resizing()
        slots()
        globalKeys()
        editingKeys()
        rebindKeys()
        phonePanel()
        phoneToolbar()
        phoneBack()
        phoneBounds()
        colours()
        exportColours()
        panelEdges()
        scrollBars()
        phoneSheets()
        phoneKeyboard()
        covered()
        phoneExportFooter()
        phoneHome()
        phoneControls()
        renameProject()
        stageStates()
        waitingEdits()
        licences()
        gallery()
        longChat()
    }
    function shell(w, h) {
        t.width = w
        LayoutClass.windowWidth = w
        t.settle()
        var s = t.make('EditorShell { x: 0; y: 0; width: ' + w + '; height: ' + h + '; projectName: "Holiday cut"; canExport: true; canUndo: true; aspect: 0.5625; stageEmpty: false;'
            + ' duration: 7056000000; property var log: [];'
            + ' onExportRequested: log.push("export"); onUndoRequested: log.push("undo"); onRedoRequested: log.push("redo");'
            + ' onImportRequested: log.push("import"); onRenameRequested: n => log.push(["rename", n]);'
            + ' onDuplicateRequested: log.push("duplicate"); onBackRequested: log.push("back");'
            + ' onShortcutRebindRequested: (a, k) => log.push(["rebind", a, k]); onShortcutsResetRequested: log.push("reset");'
            + ' onPlayToggled: p => log.push(["play", p]); onSeekRequested: v => log.push(["seek", v]); onToolPicked: id => log.push(["tool", id]); onWorkspacePicked: id => log.push(["workspace", id]) }')
        s.timeline.deleteRequested.connect(function (ids) { s.log.push(["delete", ids]) })
        s.tracks = [{ id: "v1", kind: "video", name: "Main", clips: [{ id: "A", start: 0, duration: 2 * tps, label: "A", kind: "video" }] },
                    { id: "a1", kind: "audio", name: "Music", clips: [{ id: "M", start: 0, duration: 4 * tps, label: "M" }] }]
        s.playhead = tps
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
    function desktopBounds() {
        var sizes = [[1440, 900], [1440, 789], [1280, 720], [1280, 640], [1100, 600], [1100, 560]]
        t.setClass("desktop")
        for (var i = 0; i < sizes.length; i++) {
            var s = shell(sizes[i][0], sizes[i][1])
            s.tracks = [{ id: "v1", kind: "video", name: "Main", clips: [] }]
            t.settle()
            var pictureHeight = s.player.stageRect.height
            var timelineHeight = s.timeline.height
            t.check(pictureHeight >= 200, "desktop " + sizes[i][0] + "x" + sizes[i][1] + " keeps a 200 px picture: " + pictureHeight)
            t.check(timelineHeight >= Theme.rulerHeight + s.timeline.trackPitch,
                    "desktop " + sizes[i][0] + "x" + sizes[i][1] + " keeps the timeline tracks")
            t.clear()
        }
        t.setClass("desktop")
    }
    function groupedTools() {
        t.setClass("desktop")
        var s = shell(1440, 900)
        var rail = findByName(s, "Tools")
        t.eq(rail.width, Theme.toolRailCollapsed, "desktop rail is icon-only width")
        t.check(names(s).indexOf("Expand tool rail") < 0 && names(s).indexOf("Collapse tool rail") < 0,
                "desktop rail has no expansion control")
        t.same(rail.model.map(function (entry) { return entry.id }),
               ["media", "audio", "text", "graphics", "effects-group", "colour-group", "captions", "canvas-group", "smart-group"],
               "desktop rail shows the grouped tools")
        t.check(rail.model.every(function (entry) { return entry.id !== "adjust" && entry.id !== "chat" }),
                "desktop rail leaves Adjust in Details and Chat in the top bar")
        var workspace = findByName(s, "Workspace")
        t.check(workspace !== null && workspace.model.some(function (entry) { return entry.value === "chat" }),
                "Chat remains in the desktop Workspace control")
        workspace.forceActiveFocus()
        t.key(Qt.Key_Left)
        t.same(s.log[s.log.length - 1], ["workspace", "chat"], "the keyboard can switch to Chat")
        var strip = itemsWith(rail, function (it) { return it.contentHeight !== undefined })[0]
        var repeater = itemsWith(rail, function (it) { return it.itemAt !== undefined && it.count !== undefined })[0]
        t.check(repeater.count === 9 && strip.contentHeight <= strip.height,
                "every desktop group fits at 1440x900")
        var graphics = findByName(s, "Graphics")
        t.click(t.at(graphics))
        t.eq(s.tool, "library", "a group opens its first leaf")
        t.click(t.at(findByName(s, "Draw")))
        t.eq(s.tool, "draw", "panel tabs keep the leaf tool id")
        t.click(t.at(findByName(s, "Effects")))
        t.click(t.at(findByName(s, "Graphics")))
        t.eq(s.tool, "draw", "a group remembers its last selected tab")
        t.clear()

        s = shell(1280, 560)
        rail = findByName(s, "Tools")
        strip = itemsWith(rail, function (it) { return it.contentHeight !== undefined })[0]
        repeater = itemsWith(rail, function (it) { return it.itemAt !== undefined && it.count !== undefined })[0]
        t.check(strip.contentHeight > strip.height, "the short rail scrolls when needed")
        t.check(repeater.itemAt(0).width + Theme.space3 <= rail.width + 1,
                "the scroll bar has its own space beside icons")
        rail.forceActiveFocus()
        for (var i = 0; i < 8; i++)
            t.key(Qt.Key_Down)
        var selected = repeater.itemAt(8)
        var selectedPosition = selected.mapToItem(strip, 0, 0)
        t.eq(s.tool, "smart", "arrow navigation selects the Smart tools leaf")
        t.check(selectedPosition.y >= 0 && selectedPosition.y + selected.height <= strip.height,
                "arrow navigation scrolls the selected group into view")
        t.clear()

        t.setClass("tablet")
        s = shell(960, 700)
        t.eq(findByName(s, "Tools").width, Theme.toolRailCollapsed, "tablet rail is icon-only width")
        s.tool = "adjust"
        t.check(s.activeToolGroup.tools.indexOf("adjust") >= 0 && findByName(s, "Adjust") !== null,
                "Adjust remains available on tablet")
        t.clear()

        t.setClass("phone")
        s = shell(420, 820)
        t.pause()
        t.tap(t.at(findByName(s, "Graphics")))
        t.pause()
        t.tap(t.at(findByName(s, "Draw")))
        t.eq(s.tool, "draw", "phone group tabs select a leaf")
        t.tap(t.at(findByName(s, "Done")))
        t.pause()
        t.tap(t.at(findByName(s, "Audio")))
        t.pause()
        t.tap(t.at(findByName(s, "Done")))
        t.pause()
        t.tap(t.at(findByName(s, "Graphics")))
        t.eq(s.tool, "draw", "phone groups remember their last tab")
        t.clear()

        s = shell(420, 820)
        t.pause()
        t.tap(t.at(findByName(s, "Colour")))
        t.pause()
        t.tap(t.at(findByName(s, "Adjust")))
        t.eq(s.tool, "adjust", "Adjust remains reachable on phone")
        t.clear()
        t.setClass("desktop")
    }
    function groupTabLayouts() {
        var layouts = [
            { kind: "desktop", sizes: [[1440, 900], [1280, 720], [1100, 600]] },
            { kind: "tablet", sizes: [[960, 700], [800, 600]] }
        ]
        for (var layoutIndex = 0; layoutIndex < layouts.length; layoutIndex++) {
            t.setClass(layouts[layoutIndex].kind)
            for (var sizeIndex = 0; sizeIndex < layouts[layoutIndex].sizes.length; sizeIndex++) {
                var size = layouts[layoutIndex].sizes[sizeIndex]
                var s = shell(size[0], size[1])
                for (var groupIndex = 0; groupIndex < s.toolGroups.length; groupIndex++) {
                    var group = s.toolGroups[groupIndex]
                    s.chooseToolGroup(group.id)
                    t.settle()
                    var active = s.activeGroupTools
                    if (active.length < 2)
                        continue
                    var tabs = findByName(s, group.label + " tools")
                    if (!tabs) {
                        t.check(false, group.label + " tabs are visible at " + size[0] + "x" + size[1])
                        continue
                    }
                    var tabItems = itemsWith(tabs, function (it) { return it.index !== undefined && it.modelData !== undefined })
                    if (tabItems.length === 0)
                        continue
                    t.eq(tabItems.length, active.length, group.label + " tab count at " + size[0] + "x" + size[1])
                    var panel = tabs.parent
                    while (panel && panel.title === undefined)
                        panel = panel.parent
                    t.check(panel !== null, group.label + " tabs belong to a panel")
                    if (!panel)
                        continue
                    var tabsPosition = tabs.mapToItem(panel, 0, 0)
                    t.check(tabsPosition.x >= Theme.pad - 1
                            && tabsPosition.x + tabs.width <= panel.width - Theme.pad + 1
                            && tabsPosition.y >= panel.headerHeight + Theme.space1 - 1,
                            group.label + " tabs are inset from the panel edges")
                    for (var tabIndex = 0; tabIndex < tabItems.length; tabIndex++) {
                        var position = tabItems[tabIndex].mapToItem(panel, 0, 0)
                        t.check(position.x >= -1 && position.y >= panel.headerHeight - 1
                                && position.x + tabItems[tabIndex].width <= panel.width + 1
                                && position.y + tabItems[tabIndex].height <= panel.height + 1,
                                group.label + " tab " + tabIndex + " stays inside the panel at "
                                + size[0] + "x" + size[1])
                    }
                    var last = tabItems[tabItems.length - 1]
                    var lastId = active[active.length - 1].id
                    t.click(t.at(last))
                    t.eq(s.tool, lastId, "clicking the last " + group.label + " tab picks it at "
                         + size[0] + "x" + size[1])
                    if (size[0] === 1280 && size[1] === 720 && group.id === "effects-group") {
                        var content = itemsWith(s, function (it) { return it.slot !== undefined && it.emptyTitle !== undefined && it.parent === tabs.parent })[0]
                        t.check(content !== undefined && content.height >= 200,
                                "the panel keeps 200 px of content with wrapped Effects tabs: " + (content ? content.height : "none"))
                    }
                }
                t.clear()
            }
        }
        t.setClass("desktop")
    }

    function phoneGroupTabs() {
        t.setClass("phone")
        ;[360, 390].forEach(function (width) {
            ;["graphics", "effects-group"].forEach(function (groupId) {
                var s = shell(width, 820)
                var group = s.toolGroups.filter(function (entry) { return entry.id === groupId })[0]
                t.pause()
                t.tap(t.at(findByName(s, group.label)))
                t.pause()
                var tabs = findByName(s, group.label + " tools")
                var scroller = itemsWith(tabs, function (it) { return it.contentWidth !== undefined })[0]
                var tabItems = itemsWith(tabs, function (it) { return it.index !== undefined && it.modelData !== undefined })
                var last = tabItems[tabItems.length - 1]
                var start = last.mapToItem(scroller, 0, 0)
                var edgeFraction = 0
                for (var i = 0; i < tabItems.length; i++) {
                    var position = tabItems[i].mapToItem(scroller, 0, 0)
                    if (position.x < scroller.width && position.x + tabItems[i].width > scroller.width) {
                        edgeFraction = (scroller.width - position.x) / tabItems[i].width
                        break
                    }
                }
                t.check(edgeFraction > 0 && edgeFraction < 1,
                        group.label + " shows a clipped tab at the edge at " + width + " px")
                t.check(scroller.contentWidth > scroller.width && start.x + last.width > scroller.width,
                        group.label + " starts with its last tab beyond the edge at " + width + " px")
                t.touchDrag(t.at(scroller, scroller.width - Theme.space2, scroller.height / 2),
                            t.at(scroller, Theme.space2, scroller.height / 2))
                t.pause(800) // it comes to rest
                var visible = last.mapToItem(scroller, 0, 0)
                t.check(visible.x >= 0 && visible.x + last.width <= scroller.width + 1,
                        "a swipe brings the last " + group.label + " tab into view at " + width + " px")
                t.tap(t.at(last))
                var lastId = group.tools[group.tools.length - 1]
                t.eq(s.tool, lastId, "tapping the last " + group.label + " tab picks it at " + width + " px")
                s.tool = "media"
                t.settle()
                s.tool = lastId
                t.settle()
                tabItems = itemsWith(tabs, function (it) { return it.index !== undefined && it.modelData !== undefined })
                last = tabItems[tabItems.length - 1]
                visible = last.mapToItem(scroller, 0, 0)
                t.check(visible.x >= 0 && visible.x + last.width <= scroller.width + 1,
                        "selecting " + lastId + " outside its group scrolls it into view")
                t.clear()
            })
        })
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
        var mark = function () { return findByName(s, "unsavedMark") }
        t.check(mark() === null, "no mark while everything is saved")
        s.unsaved = true
        t.settle()
        var name = findWhere(s, function (it) { return it.text === "Holiday cut" && it.visible && it.activate === undefined })
        var end = name.mapToItem(null, name.width, 0).x, dot = rectOf(mark())
        t.check(dot.x >= end && dot.x < end + Theme.space4, "unsaved changes have a mark beside the name: " + dot.x + " after " + end)
        s.exportStatus = { state: "running", fraction: 0.4 }
        t.settle()
        t.check(findByText(s, "Exporting") !== null && findByText(s, "Exporting").width > 0, "the bar says what runs")
        t.check(findByName(s, "Stop the export") !== null, "and what its button stops")
        t.clear()
    }
    // The editing keys work wherever one clicked last, and Space plays.
    function editingKeys() {
        t.setClass("desktop")
        var s = shell(1280, 800)
        s.keySequences = { play: ["Space"], split: ["Ctrl+B", "S"], marker: ["M"], select_all: ["Ctrl+A"], delete: ["Delete"] }
        s.timeline.clipsSplit.connect(function (ids, at) { s.log.push("split") })
        s.timeline.markerRequested.connect(function () { s.log.push("marker") })
        s.playhead = tps
        t.settle()
        var ruler = s.timeline.mapToItem(null, s.timeline.headerWidth + 40, Theme.rulerHeight / 2)
        var places = [["a button over the timeline", t.at(findByName(s, "Snapping"))], ["the ruler after a button", ruler],
                      ["a tool", t.at(findByName(s, "Text"))], ["Next frame", t.at(findByName(s, "Next frame"))],
                      ["the seek bar", t.at(findByName(s, "Player seek"))]]
        for (var i = 0; i < places.length; i++) {
            t.click(places[i][1])
            s.playhead = tps
            s.log = []
            t.key(Qt.Key_S, 0, "s")
            t.key(Qt.Key_M, 0, "m")
            t.key(Qt.Key_Space, 0, " ")
            t.same(s.log, ["split", "marker", ["play", true]], "after a click on " + places[i][0])
            t.key(Qt.Key_A, Qt.ControlModifier, "a")
            t.eq(s.timeline.selection.length, 2, "Ctrl+A selects the clips after a click on " + places[i][0])
            s.timeline.select([])
        }
        t.click(t.at(findByName(s, "Rename project")))
        t.pause()
        s.log = []
        t.key(Qt.Key_S, 0, "s")
        t.key(Qt.Key_Delete)
        t.same(s.log, [], "typing in a dialog edits no clip")
        t.key(Qt.Key_Escape)
        t.pause()
        t.clear()
    }
    function rebindKeys() {
        var s = shell(1280, 800)
        s.keySequences = {
            play: ["Ctrl+P"], undo: ["Ctrl+Z"], redo: ["Ctrl+Shift+Z"],
            export: ["Ctrl+E"], sheet: ["Question"]
        }
        s.forceActiveFocus()
        t.key(Qt.Key_P, Qt.ControlModifier, "p")
        t.same(s.log, [["play", true]], "the rebound play key dispatches")
        t.key(Qt.Key_Space)
        t.same(s.log, [["play", true]], "the previous play key no longer dispatches")
        s.shortcutGroups = [{ title: "Editing", items: [
            { id: "split", label: "Split at playhead", keys: ["Ctrl+B"], custom: false }
        ] }]
        s.log = []
        // the sheet is a Modal (a Popup in the window's overlay), so the search starts at its
        // content item, not the shell's item tree
        var sheet = null
        for (var i = 0; i < s.data.length; i++)
            if (s.data[i].title === "Keyboard shortcuts")
                sheet = s.data[i]
        t.key(Qt.Key_Question, Qt.ShiftModifier, "?")
        // wait for the popup's enter transition before directing keyboard input into it
        t.pause()
        var change = sheet ? findByName(sheet.contentItem, "Rebind Split at playhead") : null
        t.check(change !== null, "the shortcut sheet exposes an accessible rebind button")
        change.forceActiveFocus()
        t.key(Qt.Key_Return)
        t.key(Qt.Key_G, Qt.ControlModifier, "g")
        t.same(s.log, [["rebind", "split", "Ctrl+G"]], "capturing a key emits the rebind request")
        s.log = []
        change.forceActiveFocus()
        t.key(Qt.Key_Return)
        t.key(Qt.Key_Escape)
        t.same(s.log, [], "Escape cancels capture without rebinding")
        t.key(Qt.Key_Escape)
        t.pause()
        t.check(!sheet.opened, "and the next Escape closes the sheet")
        t.clear()
    }

    function findByText(root, text) {
        if (root.text === text && root.visible)
            return root
        for (var i = 0; i < root.children.length; i++) {
            var found = findByText(root.children[i], text)
            if (found !== null)
                return found
        }
        return null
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
    function findByAccessibleName(root, name) {
        var found = null
        function walk(it) {
            if (found) return
            if (it.Accessible.name === name && it.visible && it.width > 0) {
                found = it
                return
            }
            for (var i = 0; i < it.children.length; i++) walk(it.children[i])
        }
        walk(root)
        return found
    }


    // A tool on the phone opens its panel under the timeline: the player and the clips stay on screen.
    function phonePanel() {
        t.setClass("phone")
        var s = shell(420, 820)
        t.check(!s.toolPanel.opened, "the panel starts closed")
        var rail = findByName(s, "Media")
        t.check(rail !== null, "phone toolbar has Media")
        t.tap(t.at(rail))
        t.pause()
        t.check(s.toolPanel.opened, "tapping a tool opens its panel")
        var pl = rectOf(s.player), tl = rectOf(s.timeline), panel = rectOf(s.toolPanel)
        t.check(pl.height >= 120, "the player stays visible above the panel: " + pl.height)
        t.check(tl.height >= Theme.rulerHeight + Theme.trackHeight, "the timeline stays visible: " + tl.height)
        t.check(panel.y >= tl.y + tl.height - 2, "the panel sits below the timeline")
        t.near(panel.y + panel.height, 820, 2, "the panel reaches the bottom of the window")
        t.check(findByName(s, "Tools") === null || !findByName(s, "Tools").visible, "the toolbar gives way to the panel")
        var done = findByName(s, "Done")
        t.check(done !== null, "the panel has a Done button")
        t.tap(t.at(done))
        t.pause()
        t.check(!s.toolPanel.opened, "Done closes the panel")
        t.check(findByName(s, "Tools") !== null, "the toolbar is back")
        t.clear()
        t.setClass("desktop")
    }

    // The phone's bottom toolbar follows the selection: tools when nothing is selected, the clip's
    // actions and tools when one is.
    function phoneToolbar() {
        t.setClass("phone")
        var s = shell(420, 820)
        t.check(findByName(s, "Media") !== null && findByName(s, "Text") !== null, "no selection: the tools")
        t.check(findByName(s, "Split") === null, "no selection: no clip actions")
        s.timeline.select(["A"])
        t.settle()
        t.same(s.clipTools.map(function (e) { return e.id }),
               ["back", "split", "delete", "duplicate", "adjust", "speed", "volume", "color", "filters", "effects", "transitions", "animations", "mask", "chroma", "crop", "more"],
               "the back tile leads, then the cutting actions and tools")
        var clipRail = itemsWith(s, function (it) { return it.horizontal === true && it.model !== undefined })[0]
        var strip = itemsWith(clipRail, function (it) { return it.contentWidth !== undefined })[0]
        t.check(strip.contentWidth > strip.width && strip.clip, "the clipped edge shows that more clip actions and tools follow")
        var actionRects = ["Split", "Delete", "Duplicate"].map(function (name) { return rectOf(findByName(s, name)) })
        t.check(actionRects[0].x < actionRects[1].x && actionRects[1].x < actionRects[2].x
                && actionRects[2].x + actionRects[2].width <= 420, "the three cutting actions fit behind the leading Back tile")
        ;["Tools", "Split", "Adjust", "Speed"].forEach(function (name) {
            t.check(findByName(s, name) !== null, "the toolbar shows " + name)
        })
        s.log = []
        s.pickPhoneTool("duplicate")
        t.same(s.log, ["duplicate"], "Duplicate reaches the host")
        s.log = []
        s.pickPhoneTool("delete")
        t.same(s.log, [["delete", ["A"]]], "Delete removes the selection")
        t.tap(t.at(findByName(s, "Adjust")))
        t.pause()
        t.check(s.toolPanel.opened && s.tool === "adjust", "a clip tool opens its panel")
        t.tap(t.at(findByName(s, "Done")))
        t.pause()
        var back = itemsWith(s, function (it) { return it.name === "Tools" && it.selected !== undefined })[0]
        t.tap(t.at(back))
        t.same(s.timeline.selection, [], "the back tile clears the selection")
        t.check(names(s).indexOf("Split") < 0, "the tools are back")
        t.clear()
        ;[320, 360, 390, 412, 430].forEach(function (width) {
            var narrow = shell(width, 820)
            narrow.timeline.select(["A"])
            t.settle()
            var narrowRail = itemsWith(narrow, function (it) { return it.horizontal === true && it.model !== undefined })[0]
            var narrowStrip = itemsWith(narrowRail, function (it) { return it.contentWidth !== undefined })[0]
            var cells = itemsWith(narrowRail, function (it) { return it.itemAt !== undefined && it.count !== undefined })[0]
            var edgeFraction = 0
            var edgeCell = null
            for (var i = 0; i < cells.count; i++) {
                var cell = cells.itemAt(i)
                var position = cell.mapToItem(narrowStrip, 0, 0)
                if (position.x < narrowStrip.width && position.x + cell.width > narrowStrip.width) {
                    edgeCell = cell
                    edgeFraction = (narrowStrip.width - position.x) / cell.width
                    break
                }
            }
            t.check(edgeCell !== null && edgeFraction >= 0.25 && edgeFraction <= 0.75,
                    "the phone toolbar exposes half a cell at " + width + " px (" + edgeFraction + ")")
            t.check(edgeCell !== null && edgeCell.width >= Theme.hitMinTouch
                    && Math.abs(edgeCell.width - Theme.toolRailWidth) <= Theme.space4,
                    "toolbar cells stay touch-sized and near nominal at " + width + " px")
            t.clear()
        })
        t.setClass("desktop")
    }

    // The back key closes an open panel first, then leaves for the projects.
    function phoneBack() {
        t.setClass("phone")
        var s = shell(420, 820)
        s.forceActiveFocus()
        s.toolPanel.open()
        t.pause()
        t.key(Qt.Key_Back)
        t.pause()
        t.check(!s.toolPanel.opened, "Back closes the panel")
        t.same(s.log, [], "Back does not leave while a panel was open")
        t.key(Qt.Key_Back)
        t.same(s.log, ["back"], "Back leaves for the projects")
        t.clear()
        t.setClass("desktop")
    }

    // The keyboard takes the bottom of the window: the field in use and the picture stay in view.
    function phoneKeyboard() {
        t.setClass("phone")
        var sizes = [[390, 844, 336], [360, 640, 260], [844, 390, 210]]
        for (var i = 0; i < sizes.length; i++) {
            var label = "typing at " + sizes[i][0] + "x" + sizes[i][1]
            var s = shell(sizes[i][0], sizes[i][1])
            s.toolSlots = { text: t.component('Component { ScrollArea { Rectangle { width: 10; height: 500; color: "gray" } Field { y: 400; width: 200; name: "Words" } } }', s) }
            s.pickPhoneTool("text")
            t.pause()
            var field = findByName(s, "Words")
            field.forceActiveFocus()
            LayoutClass.keyboardHeight = sizes[i][2]
            t.pause()
            var line = sizes[i][1] - sizes[i][2]
            var at = rectOf(field)
            t.check(at.y >= 0 && at.y + at.height <= line + 1, label + ": the field is above the keyboard: " + at.y + " to " + (at.y + at.height) + " of " + line)
            t.check(rectOf(s.player).height >= 60, label + ": the picture stays: " + rectOf(s.player).height)
            var whole = " at 0,0 " + sizes[i][0] + "x" + sizes[i][1] // the shell and its background
            var bad = overflow(s, sizes[i][0], line).filter(function (b) { return b.indexOf(whole) < 0 })
            t.same(bad, [], label + ": nothing is under the keyboard: " + bad.join("; "))
            LayoutClass.keyboardHeight = 0
            t.pause()
            t.check(s.timeline.visible && s.timeline.height > Theme.trackHeight, label + ": the timeline comes back")
            t.clear()
        }
        var md = t.make('Modal { title: "Rename"; acceptText: "Save"; Field { width: 200; name: "Words" } }')
        md.open()
        LayoutClass.keyboardHeight = 300
        t.pause()
        t.near(md.y + md.height, t.height - 300, 1, "a dialog stands on the keyboard")
        md.close()
        LayoutClass.keyboardHeight = 0
        t.clear()
        t.setClass("desktop")
    }

    // What is behind a dialog, a sheet or a menu is not there for a screen reader.
    function covered() {
        var kinds = ['Modal { title: "Ask"; Btn { text: "Inside" } }', 'BottomSheet { title: "Ask"; Btn { text: "Inside" } }',
                     'PopupMenu { name: "Ask"; model: [{ label: "Inside" }] }']
        var classes = ["desktop", "phone"]
        for (var c = 0; c < classes.length; c++) {
            for (var i = 0; i < kinds.length; i++) {
                t.setClass(classes[c])
                var behind = t.make('Btn { text: "Behind" }')
                var popup = t.make(kinds[i])
                t.check(!behind.Accessible.ignored, "a control is there at first")
                popup.popupAt ? popup.popupAt(100, 100) : popup.open()
                t.pause()
                t.check(behind.Accessible.ignored, classes[c] + ": it is not behind " + kinds[i].split(" ")[0])
                var inside = findByName(popup.contentItem, "Inside")
                t.check(inside === null || !inside.Accessible.ignored, classes[c] + ": what is in it is there")
                popup.close()
                t.pause()
                t.check(!behind.Accessible.ignored, classes[c] + ": and the rest again when it is closed")
                t.clear()
            }
        }
        t.setClass("desktop")
    }

    // Menus are action sheets, dialogs dock to the bottom edge, pickers open as sheets.
    function phoneSheets() {
        t.setClass("phone")
        var menu = t.make('PopupMenu { name: "Project"; model: [{label: "Save", icon: "save"}, {label: "Off", enabled: false}, {label: "Delete", danger: true}]; property var log: []; onTriggered: (i, e) => log.push(e.label) }')
        menu.popupAt(10, 10)
        t.pause()
        t.check(menu.opened && menu.modal, "a phone menu is a modal sheet")
        t.near(menu.width, t.width, 1, "the action sheet spans the window")
        t.near(menu.y + menu.height, t.height, 1, "the action sheet is docked to the bottom edge")
        t.check(menu.rowHeight >= Theme.hitMinTouch, "action sheet rows are touch sized: " + menu.rowHeight)
        t.tap(Qt.point(t.width / 2, menu.y + menu.height - Theme.rowTall / 2 - Theme.space2))
        t.pause()
        t.same(menu.log, ["Delete"], "tapping a sheet row triggers it")
        t.check(!menu.opened, "the sheet closes after a choice")
        t.clear()

        var dd = t.make('Dropdown { model: ["A", "B", "C"]; current: 0; x: 20; y: 20; width: 200; name: "Pick" }')
        t.tap(t.at(dd))
        t.pause()
        var picker = null
        for (var i = 0; i < dd.data.length; i++)
            if (dd.data[i].sheet !== undefined)
                picker = dd.data[i]
        t.check(picker !== null && picker.opened && picker.y + picker.height >= t.height - 1, "a dropdown opens as a sheet at the bottom")
        t.key(Qt.Key_Escape)
        t.clear()
        var pool = t.make('MediaPanel { x: 0; y: 0; width: 360; height: 400; property int asked: 0; onLibraryRequested: asked++ }')
        t.pause()
        t.tap(t.at(findByName(pool, "Browse the library that comes with Reframe")))
        t.eq(pool.asked, 1, "the library is one tap away from an empty project")
        t.clear()
        var shelf = t.make('LibraryPanel { x: 0; y: 0; width: 360; height: 600; property var log: [];'
            + ' run: (action, args) => { if (action !== "search_library") log.push([action, args]); return ({ ok: true, data: { folders: [], items: ['
            + ' { key: "icon/heart", name: "Heart", kind: "icon", group: "Icons", path: "M2 9.5", favourite: false },'
            + ' { key: "sfx/ding", name: "Ding", kind: "sound", group: "Bells", path: null, favourite: true }] } }) } }')
        t.pause()
        t.tap(t.at(findByAccessibleName(shelf, "Listen to Ding")))
        t.pause()
        t.check(findByAccessibleName(shelf, "Listen to Heart") === null, "a picture cannot be heard")
        t.tap(t.at(findByAccessibleName(shelf, "Stop Ding")))
        t.tap(t.at(findByAccessibleName(shelf, "Keep Heart as a favourite")))
        t.pause()
        t.tap(t.at(findByAccessibleName(shelf, "Add Heart")))
        t.pause()
        t.same(shelf.log, [["listen_to_library", { key: "sfx/ding" }], ["listen_to_library", {}],
                           ["set_favourite", { key: "icon/heart", on: true }], ["add_from_library", { key: "icon/heart" }]],
               "the library listens, keeps and adds")
        t.clear()

        var md = t.make('Modal { title: "Rename"; acceptText: "Save"; property var log: []; onAccepted: log.push("ok"); onRejected: log.push("no") }')
        md.open()
        t.pause()
        t.near(md.y + md.height, t.height, 1, "a phone dialog is docked to the bottom edge")
        t.near(md.width, t.width, 1, "a phone dialog spans the window")
        var accept = findByName(md.contentItem, "Save")
        var cancel = findByName(md.contentItem, "Cancel")
        t.check(accept !== null && cancel !== null && Math.abs(accept.width - cancel.width) < 1, "the dialog buttons share the width")
        t.tap(t.at(accept))
        t.pause()
        t.same(md.log, ["ok"], "the dialog accepts by touch")
        t.clear()

        var sheet = t.make('NewProjectSheet { property var log: []; onChosen: project => log.push(project); canAsk: true; purposes: [{id: "youtube", name: "YouTube thumbnail", sizes: [[1280, 720]]}];'
            + ' presets: [{id: "vertical9x16", label: "9:16", ratio_w: 9, ratio_h: 16, width: 1080, height: 1920}, {id: "landscape16x9", label: "16:9", ratio_w: 16, ratio_h: 9, width: 1920, height: 1080}] }')
        sheet.start(null)
        t.pause()
        t.key(Qt.Key_Return)
        t.pause()
        t.same(sheet.log.map(function (p) { return [p.kind, p.width, p.height, p.photo, p.words, p.purpose] }), [["video", 1080, 1920, "", "", ""]], "Enter makes a vertical video at once")
        sheet.log = []
        sheet.start(null)
        t.pause()
        t.tap(t.at(findByName(sheet.contentItem, "Canvas 16:9")))
        t.tap(t.at(findByName(sheet.contentItem, "Create project")))
        t.pause()
        t.same([sheet.log[0].width, sheet.log[0].height], [1920, 1080], "Create reports the chosen canvas")

        sheet.log = []
        sheet.start(null)
        t.pause()
        t.tap(t.at(findByName(sheet.contentItem, "Design")))
        sheet._purpose(0)
        t.eq(sheet.sideWidth + "x" + sheet.sideHeight, "1280x720", "what a design is for gives its size")
        sheet.words = "A poster for our jazz night"
        t.tap(t.at(findByName(sheet.contentItem, "Cancel")))
        t.pause()
        t.same(sheet.log, [], "cancelling makes nothing")
        sheet.start(null)
        t.pause()
        t.eq(sheet.words, "A poster for our jazz night", "and keeps what was described")
        t.tap(t.at(findByName(sheet.contentItem, "Design")))
        sheet._purpose(0)
        t.tap(t.at(findByName(sheet.contentItem, "Create project")))
        t.pause()
        t.same([sheet.log[0].kind, sheet.log[0].purpose, sheet.log[0].words], ["design", "youtube", "A poster for our jazz night"], "a design says what it is for")
        sheet.done()
        sheet.start({ photo: "/tmp/Beach.jpg" })
        t.pause()
        t.eq(sheet.words, "", "a description is used once")
        t.check(findByName(sheet.contentItem, "Canvas 16:9") === null, "a photo has a size already")
        t.tap(t.at(findByName(sheet.contentItem, "Open the photo")))
        t.pause()
        t.same([sheet.log[1].kind, sheet.log[1].photo], ["photo", "/tmp/Beach.jpg"], "a photo that was opened with the app is taken")
        t.clear()

        // ---- the canvas
        var canvas = t.make('Item { id: host; width: 600; height: 400; property alias look: look; property alias overlay: overlay; property alias rulers: rulers; property var edits: [];'
            + ' CanvasLook { id: look; stage: Qt.size(600, 400); picture: Qt.size(1080, 1350); density: 2 }'
            + ' GraphicOverlay { id: overlay; anchors.fill: parent; canvasScale: look.scale; originX: look.place.x; originY: look.place.y }'
            + ' CanvasRulers { id: rulers; anchors.fill: parent; look: look; guides: ({ x: [540], y: [] }); onGuidesEdited: guides => host.edits.push(guides) } }')
        var look = canvas.look
        t.near(look.place.height, 400 - 2 * look.margin, 1, "a picture fits into the canvas at first")
        ;[0.05, 1, 64].forEach(function (level) {
            look.zoomTo(level)
            ;[[0, 0], [540.25, 675.5], [1079.75, 1349]].forEach(function (at) {
                var back = canvas.overlay.toCanvas(canvas.overlay.stageX(at[0]), canvas.overlay.stageY(at[1]))
                t.near(back.x, at[0], 1e-6, "from the picture to the pointer and back at " + level * 100 + "%, across")
                t.near(back.y, at[1], 1e-6, "from the picture to the pointer and back at " + level * 100 + "%, down")
            })
        })
        look.fit()
        var under = canvas.overlay.toCanvas(420, 130)
        look.zoomTo(16, 420, 130)
        var still_ = canvas.overlay.toCanvas(420, 130)
        t.near(still_.x, under.x, 1 / 16, "zooming keeps what is under the pointer")
        t.near(still_.y, under.y, 1 / 16, "zooming keeps what is under the pointer, down")
        var seen = look.part()
        t.same([seen.scale, seen.width, seen.height], [16, 1200, 800], "only what can be seen is asked for, in pixels of the screen")
        look.pan(1e6, 1e6)
        t.check(look.part() !== null, "the picture cannot be lost")
        look.show(500, 600, 100, 50)
        t.near(canvas.overlay.stageX(550), 300, 1, "what is shown is in the middle")
        look.fit()
        t.pause()
        var ruler = findByName(canvas, "Ruler across")
        t.check(ruler !== null && findByName(canvas, "Upright guide at 540") !== null, "rulers and guides can be found by name")
        t.drag(Qt.point(300, 10), Qt.point(300, 200))
        t.pause()
        var made = canvas.edits[canvas.edits.length - 1]
        t.check(made !== undefined && made.x.length === 1 && made.y.length === 1, "a guide is pulled out of the ruler")
        if (made)
            t.near(made.y[0], canvas.overlay.toCanvas(300, 200).y, 1, "and is where it was let go")
        var line = canvas.overlay.stageX(540)
        t.drag(Qt.point(line, 300), Qt.point(5, 300))
        t.pause()
        t.same(canvas.edits[canvas.edits.length - 1].x, [], "a guide dropped on the ruler is gone")
        t.clear()

        var strip = t.make('PictureStrip { width: 300; property var log: []; open: -7; stills: [{id: -7, name: "Front", width: 100, height: 100}, {id: -8, name: "Back", width: 100, height: 100}];'
            + ' onPicked: id => log.push(["picked", id]); onMoved: (id, index) => log.push(["moved", id, index]); onAdded: log.push(["added"]) }')
        t.pause()
        t.tap(t.at(findByName(strip, "Back")))
        findByName(strip, "Front").forceActiveFocus()
        t.key(Qt.Key_Right, Qt.AltModifier)
        t.pause()
        t.tap(t.at(findByName(strip, "Add an empty picture")))
        t.same(strip.log, [["picked", -8], ["moved", -7, 1], ["added"]], "pictures are picked, sorted and added in the strip")
        t.clear()

        var importSheet = t.make('ImportSheet { property string chosen: ""; onPhotosRequested: chosen = "photos"; onFilesRequested: chosen = "files" }')
        importSheet.open()
        t.pause()
        t.tap(t.at(findByName(importSheet.contentItem, "Photos & videos")))
        t.pause()
        t.eq(importSheet.chosen, "photos", "the photo row asks for the photo library")
        t.check(!importSheet.opened, "choosing a source closes the sheet")
        importSheet.open()
        t.pause()
        t.tap(t.at(findByName(importSheet.contentItem, "Files")))
        t.pause()
        t.eq(importSheet.chosen, "files", "the files row asks for the document picker")
        t.clear()

        var share = t.make('ShareSheet { property string chosen: ""; count: 2; onNewProjectRequested: chosen = "new"; onAddRequested: chosen = "add" }')
        share.open()
        t.pause()
        t.check(findByName(share.contentItem, "Add to the open project") === null, "without a project there is nothing to add to")
        t.tap(t.at(findByName(share.contentItem, "Start a new project")))
        t.pause()
        t.eq(share.chosen, "new", "shared media can start a project")
        share.projectName = "Holiday"
        share.open()
        t.pause()
        t.tap(t.at(findByName(share.contentItem, "Add to the open project")))
        t.pause()
        t.eq(share.chosen, "add", "or go into the open one")
        var compare = t.make('VersionsDialog { property var log: []; run: (action, args) => { log.push([action, args]); return ({ ok: true }) };'
            + ' offer: ({ id: 1, ready: 0, pictures: 40, picked: null, versions: [{ draft: 4, label: "Calm" }, { draft: 5, label: "Fast" }] }) }')
        compare.ask = 9
        compare.open()
        t.pause()
        t.click(t.at(findByAccessibleName(compare.contentItem, "Use this: Fast")))
        t.pause()
        t.same(compare.log, [["answer", { ask: 9, text: "Fast" }]], "picking a version answers the question")
        t.check(!compare.opened, "and closes the comparison")
        compare.log = []
        compare.ask = -1
        compare.offer = Object.assign({}, compare.offer, { picked: 5 })
        compare.open()
        t.pause()
        t.check(!findByAccessibleName(compare.contentItem, "In the project: Fast").enabled, "the picked one is not offered twice")
        t.click(t.at(findByAccessibleName(compare.contentItem, "Use this: Calm")))
        t.pause()
        t.same(compare.log, [["choose_version", { draft: 4 }]], "another one can take its place later")
        t.clear()

        var ex = t.make('ExportSheet { property var started: null; property int cancels: 0; property int shares: 0; property int photos: 0; onShareRequested: shares++; onPhotosRequested: photos++; onStartRequested: (o, ext) => started = o; onCancelRequested: cancels++;'
            + ' canvasWidth: 1080; canvasHeight: 1920; canvasFps: 30; resolutions: [720, 1080, 2160]; ranges: [{label: "Whole timeline"}, {label: "Selected clip", clip: "A"}];'
            + ' presets: [{id: "mp4_h264", label: "MP4", extension: "mp4", kind: "video", lossy: true}, {id: "mp3", label: "MP3", extension: "mp3", kind: "audio"}] }')
        ex.open()
        t.pause()
        var moreOptions = findByName(ex.contentItem, "More options")
        t.check(moreOptions !== null, "the phone export form groups rarely changed fields")
        var formScroll = moreOptions
        while (formScroll && formScroll.contentY === undefined)
            formScroll = formScroll.parent
        formScroll.contentY = formScroll.contentHeight - formScroll.height
        t.settle()
        t.tap(t.at(moreOptions))
        t.pause()
        t.check(findByName(ex.contentItem, "Part to export") !== null, "the selected clip is in More options")
        var exportButton = findByName(ex.contentItem, "Export")
        var footerPosition = exportButton.mapToItem(ex.contentItem, 0, 0)
        t.check(footerPosition.y + exportButton.height <= ex.contentItem.height - ex.safeBottom,
                "the Export button stays visible above the safe area")
        t.tap(t.at(exportButton))
        t.pause()
        t.same([ex.started.preset, ex.started.crf, ex.started.short_side], ["mp4_h264", 23, undefined], "Export reports the choices")
        ex.status = { state: "running", fraction: 0.4, output: "", error: "" }
        t.pause()
        t.check(ex.running && findByName(ex.contentItem, "Cancel export") !== null, "a running export shows Cancel")
        t.tap(t.at(findByName(ex.contentItem, "Cancel export")))
        t.eq(ex.cancels, 1, "Cancel reaches the host")
        ex.status = { state: "finished", fraction: 1, output: "/m/out.mp4", error: "" }
        t.pause()
        t.check(ex.showFinished && findByName(ex.contentItem, "Done") !== null, "a finished export shows its outcome")
        t.tap(t.at(findByName(ex.contentItem, "Done")))
        t.pause()
        t.check(!ex.opened, "Done closes the export sheet")
        // a phone hides the place it writes to, so the file has to get out of the app
        t.check(!findByName(ex.contentItem, "Share"), "a file that can be found needs no Share")
        ex.system = "android"
        ex.resultPending = true
        ex.open()
        t.pause()
        t.check(!findByName(ex.contentItem, "Share").enabled, "Share waits until the file is in its place")
        ex.kept = { place: "Movies/Reframe", failed: 0 }
        t.pause()
        t.eq(ex.outcome, "Saved to Movies/Reframe on this device", "Android says the folder")
        t.tap(t.at(findByName(ex.contentItem, "Share")))
        t.eq(ex.shares, 1, "Share reaches the host")
        ex.system = "ios"
        ex.kept = null
        t.pause()
        t.tap(t.at(findByName(ex.contentItem, "Save to Photos")))
        t.eq(ex.photos, 1, "Save to Photos reaches the host")
        ex.kept = { place: "", failed: 1 }
        t.pause()
        t.check(ex.lost && findByName(ex.contentItem, "Save to Photos") !== null, "a refusal can be tried again")
        ex.status = { state: "finished", fraction: 1, output: "/m/out.mp3", error: "" }
        t.pause()
        t.check(!findByName(ex.contentItem, "Save to Photos"), "Photos takes no sound")
        ex.close()
        t.pause()
        t.clear()
        t.setClass("desktop")
    }
    function phoneExportFooter() {
        t.setClass("phone")
        var sizes = [[390, 844], [360, 640], [844, 390]]
        for (var i = 0; i < sizes.length; i++) {
            t.width = sizes[i][0]
            t.height = sizes[i][1]
            LayoutClass.windowWidth = sizes[i][0]
            var ex = t.make('ExportSheet { ranges: [{label: "Whole timeline"}, {label: "Selected clip", clip: "A"}];'
                + ' presets: [{id: "mp4_h264", label: "MP4", extension: "mp4", kind: "video", lossy: true}] }')
            ex.open()
            t.pause()
            var button = findByName(ex.contentItem, "Export")
            t.check(button !== null && button.visible, "Export is present at " + sizes[i][0] + "x" + sizes[i][1])
            var p = button.mapToItem(ex.contentItem, 0, 0)
            t.check(p.y + button.height <= ex.contentItem.height - ex.safeBottom,
                    "Export stays above the safe area at " + sizes[i][0] + "x" + sizes[i][1])
            ex.close()
            t.pause()
            t.clear()
        }
        t.width = 420
        t.height = 820
        t.setClass("desktop")
    }

    // The start page lists the projects and starts a new one.
    function phoneHome() {
        t.setClass("phone")
        var h = t.make('ProjectHome { x: 0; y: 0; width: 393; height: 800; property var log: []; recent: [{path: "/p/a", name: "Summer trip", exists: true, modified: 1760000000000, poster: "", kind: "photo"}, {path: "/p/b", name: "Old draft", exists: false}];'
            + ' onNewRequested: log.push("new"); onOpenRequested: log.push("open"); onRecentOpened: p => log.push(["open", p]); onRecentForgotten: p => log.push(["forget", p]); onDeleteRequested: (p, n) => log.push(["delete", p, n]) }')
        t.settle()
        var dateLabel = "Photo · " + Qt.locale().toString(new Date(1760000000000), Locale.ShortFormat)
        t.check(findByText(h, dateLabel) !== null, "recent project cards show their saved date")
        t.tap(t.at(findByName(h, "New project")))
        t.tap(t.at(findByName(h, "Open a project folder")))
        t.tap(t.at(findByName(h, "Summer trip")))
        t.same(h.log, ["new", "open", ["open", "/p/a"]], "the start page reports its actions")
        t.check(findByName(h, "Continue editing Draft") === null, "no resume entry without an open project")
        h.resumeName = "Draft"
        h.resumeUnsaved = true
        h.resumeRequested.connect(function () { h.log.push("resume") })
        t.settle()
        h.log = []
        t.tap(t.at(findByName(h, "Continue editing Draft")))
        t.same(h.log, ["resume"], "an open project can be resumed from the start page")
        h.resumeName = ""
        t.settle()
        var missing = findByName(h, "Old draft (folder missing)")
        h.log = []
        t.tap(t.at(missing, 20, 20))
        t.same(h.log, [], "a project whose folder is gone cannot be opened")
        t.tap(t.at(findByName(h, "Actions for Old draft")))
        t.key(Qt.Key_Down)
        t.key(Qt.Key_Return)
        t.same(h.log, [["forget", "/p/b"]], "but it can be taken off the list")
        h.library = true
        h.log = []
        t.settle()
        t.check(!findByName(h, "Open a project folder"), "no folder dialog where the app keeps the projects")
        t.tap(t.at(findByName(h, "Actions for Summer trip")))
        t.key(Qt.Key_Down)
        t.key(Qt.Key_Return)
        t.same(h.log, [["delete", "/p/a", "Summer trip"]], "a project kept by the app can be deleted")
        h.library = false
        var small = JSON.parse(t.drv.a11yScan()).filter(function (e) { return e.enabled && (e.width < 44 || e.height < 44) })
        t.same(small.map(function (e) { return e.name }), [], "start page: every control is at least 44 px")
        h.recent = []
        t.settle()
        t.check(findByName(h, "Summer trip") === null, "an empty list shows its empty state")
        t.clear()
        t.setClass("desktop")
    }

    // The touch-only controls: sliders, option tiles, the media pool and the inspector.
    function phoneControls() {
        t.setClass("phone")
        var sl = t.make('StackedSlider { x: 10; y: 10; width: 300; label: "Opacity"; from: 0; to: 1; step: 0.01; defaultValue: 1; value: 1; property var log: []; onMoved: v => log.push(v) }')
        t.settle()
        t.check(sl.height >= 2 * Theme.hitMinTouch - 1, "a touch slider has a full-size track: " + sl.height)
        t.tap(Qt.point(sl.mapToItem(null, 0, 0).x + sl.width / 2, sl.mapToItem(null, 0, 0).y + sl.height - Theme.controlHeight / 2))
        t.check(sl.log.length > 0 && Math.abs(sl.log[sl.log.length - 1] - 0.5) < 0.06, "tapping the track sets the value: " + JSON.stringify(sl.log))
        t.clear()

        var grid = t.make('OptionGrid { x: 0; y: 0; width: 360; height: 300; noneLabel: "None"; current: "b"; property var log: []; model: [{id: "a", name: "Alpha"}, {id: "b", name: "Beta"}]; onPicked: id => log.push(id); onCleared: log.push("none") }')
        t.settle()
        t.tap(t.at(findByName(grid, "Alpha")))
        t.tap(t.at(findByName(grid, "None")))
        t.same(grid.log, ["a", "none"], "option tiles report their choice")
        t.clear()

        // What the tiles ask the session for, which is not there in this test: no clip, so no pictures.
        grid = t.make('OptionGrid { x: 0; y: 0; width: 360; height: 300; noneLabel: "None"; lookClip: 7; model: [{id: "fade", name: "Fade"}, {id: "key:luts/warm", name: "Warm", look: "warm"}, {id: "s", name: "Star", picture: "x.png"}] }')
        t.eq(grid._picture(grid.model[0]), "", "no picture without a clip")
        t.eq(grid._picture(grid.model[2]), "x.png", "a picture of its own")
        t.clear()
        var still = Qt.createQmlObject('OptionGrid { width: 360; height: 300; visible: false; model: []; noneLabel: "None"; lookClip: 7; lookKind: "head"; lookKey: "k" }', t)
        var fade = { id: "fade", name: "Fade" }, side = Math.min(256, Math.ceil(Theme.rowTall * still.Screen.devicePixelRatio))
        t.eq(still._picture(fade), "image://thumbs/look/7/head/fade/" + side + "/k", "a transition of the selected clip")
        t.eq(still._picture({ id: "key:luts/warm", look: "warm" }), "image://thumbs/look/7/head/warm/" + side + "/k", "the name the session knows")
        t.eq(still._picture(still.entries[0]), "", "None has no picture")
        still.current = "fade"
        t.eq(still._picture(fade), "image://thumbs/look/7/head/fade/" + side + "/k" + (Theme.reducedMotion ? "" : "/0"), "on touch the picked one moves")
        still.destroy()

        var media = t.make('MediaPanel { x: 0; y: 0; width: 360; height: 400; property var log: []; assets: [{id: 7, name: "clip.mp4", kind: "video", duration: 7056000000, missing: false, poster: ""}]; onAssetAdded: id => log.push(id); onImportRequested: log.push("import") }')
        t.settle()
        var cell = findByName(media, "clip.mp4")
        t.check(cell !== null && cell.addable, "phone media cells are marked as addable")
        t.tap(t.at(cell))
        t.same(media.log, ["7"], "a tap adds the clip")
        t.clear()

        var insp = t.make('InspectorPanel { x: 0; y: 0; width: 360; height: 400; focusSection: "speed"; property var log: []; onPropertyEdited: (p, v) => log.push([p, v]);'
            + ' inspector: ({ clip: 1, sections: [{id: "opacity", label: "Opacity", properties: [{path: "opacity", label: "Opacity", type: "number", value: 1, default: 1, min: 0, max: 1, step: 0.01, options: [], keyframable: false, keyframed: false, key_here: false}]},'
            + ' {id: "speed", label: "Speed", properties: [{path: "speed", label: "Speed", type: "number", value: 1, default: 1, min: 0.01, max: 100, step: 0.01, options: [], keyframable: false, keyframed: false, key_here: false}]}] }) }')
        t.pause(400)
        t.check(findByName(insp, "Opacity") === null, "a focused tool shows only its section")
        t.tap(t.at(findByName(insp, "2x")))
        t.same(insp.log, [["speed", 2]], "the speed tool offers preset rates")
        insp.focusSection = ""
        insp.log = []
        insp.inspector = { clip: 1, sections: [{ id: "text", label: "Text", properties: [{ path: "text.text", label: "Text", type: "text", value: "One",
            default: "", options: [], keyframable: false, keyframed: false, key_here: false }] }] }
        t.pause(400)
        var words = findWhere(insp, function (it) { return it.name === "Text" && it.lineCount !== undefined })
        t.check(words.width > insp.width - 4 * Theme.space4, "the text of a title has the width of the panel: " + words.width)
        words.forceActiveFocus()
        words.cursorPosition = 3
        t.key(Qt.Key_Return)
        t.key(Qt.Key_A, 0, "a")
        t.same(insp.log, [], "Enter makes a new line")
        words.focus = false
        t.same(insp.log, [["text.text", "One\na"]], "a text of several lines is kept when it is left")
        t.clear()
        t.setClass("desktop")
    }

    function colours() {
        t.setClass("desktop")
        var normal = '{ range: "normal", precision: "standard", blending: "classic" }'
        var canvas = t.make('CanvasPanel { x: 0; y: 0; width: 360; height: 900; property var log: [];'
            + ' project: ({ width: 1920, height: 1080, fps_num: 30, fps_den: 1, background: { solid: "#000000" }, color: ' + normal + ', tried_color: null, hdr_video_count: 2 });'
            // The collector runs while the panel still holds what it sends, as it may at any time.
            + ' onColorTried: c => { gc(); log.push(["try", c === null ? null : c.range]); project = Object.assign({}, project, { tried_color: c }) }'
            + ' onColorPicked: c => { gc(); log.push(["set", c.range, c.precision, c.blending]); project = Object.assign({}, project, { color: c, tried_color: null }) } }')
        t.settle()
        var range = findByName(canvas, "Brightness range")
        t.check(findByName(canvas, "Mark what is brighter than white") === null, "a normal project has no HDR helpers")
        t.check(findByName(canvas, "Use HDR") === null, "nothing is asked before HDR is picked")
        range.choose(1)
        t.settle()
        t.same(canvas.log, [["try", "hdr"]], "picking HDR only tries it")
        t.eq(range.current, 1, "the control shows what is tried")
        t.check(findByText(canvas, "2 HDR videos keep their full highlights.") !== null, "the card says what changes")
        findByName(canvas, "Keep as it was").activated()
        t.settle()
        t.same(canvas.log[1], ["try", null], "the trial can be ended")
        t.eq(range.current, 0, "and the control returns")
        range.choose(1)
        t.settle()
        findByName(canvas, "Use HDR").activated()
        t.settle()
        t.same(canvas.log[3], ["set", "hdr", "standard", "classic"], "HDR is set from the card")
        t.check(findByName(canvas, "Use HDR") === null, "the card is gone afterwards")
        t.check(!findByName(canvas, "Finer steps, for 10-bit video").enabled, "HDR always has the finer steps")
        canvas.project = Object.assign({}, canvas.project, { color: { range: "hdr", precision: "high", blending: "classic" }, tried_color: null })
        t.settle()
        t.check(findByName(canvas, "Mark what is brighter than white") !== null, "an HDR project can mark its highlights")
        t.check(findByName(canvas, "HDR picture in its own window") === null, "without an HDR window where there is none")
        canvas.canShowHdr = true
        canvas.hdrWindow = true
        t.settle()
        t.check(findByText(canvas, "This screen shows normal colours. Move the window to an HDR screen, or switch HDR on in the system settings.") !== null, "a normal screen is said to be one")
        canvas.hdrOnScreen = true
        t.settle()
        t.check(findByText(canvas, "Drag across the picture to compare it with a normal screen.") !== null, "and an HDR screen can compare")
        t.clear()

        var scale = '{ unit: "%", levels: [{ value: 0, position: 0 }, { value: 100, position: 1 }], targets: [{ name: "R", x: 0.4, y: 0.1 }] }'
        var nits = '{ unit: "nits", levels: [{ value: 0, position: 0 }, { value: 10000, position: 1 }], targets: [] }'
        var grade = t.make('ColorPanel { x: 0; y: 0; width: 360; height: 900; property var log: []; inspector: ({ clip: 1, kind: "video", lut: 7, curves: {}, hsl: [] });'
            + ' luts: [{ id: 7, name: "log.cube", lut_colors: { input: "normal", output: "normal" } }]; scales: ({ normal: ' + scale + ', hdr: ' + nits + ', skin_tone: 123 });'
            + ' onMeasuringToggled: on => { log.push(on); measuring = on } onLutColorsEdited: (id, c) => log.push([id, c.input, c.output]) }')
        t.settle()
        t.check(findByName(grade, "Scope") === null, "the scopes are off at first")
        findByName(grade, "Show scopes").toggled(true)
        t.settle()
        t.check(findByName(grade, "Scope") !== null, "they can be switched on")
        t.check(findByText(grade, "Brightness in percent. What reaches 0 or 100 may be cut off") !== null, "normal projects are in percent")
        grade.hdr = true
        t.settle()
        t.check(findByText(grade, "Brightness in nits. 203 is a white page") !== null, "HDR projects are in nits")
        findByName(grade, "Look is made for").picked(1, "hlg")
        t.same(grade.log, [true, ["7", "hlg", "normal"]], "a look says what it is made for")
        t.clear()
    }

    function exportColours() {
        var form = t.make('ExportForm { width: 360; canvasWidth: 1920; canvasHeight: 1080;'
            + ' presets: [{ id: "mp4-h264", label: "MP4", kind: "video", extension: "mp4" }, { id: "webm-vp9", label: "WebM", kind: "video", extension: "webm" }, { id: "wav", label: "WAV", kind: "audio", extension: "wav" }];'
            + ' available: ({ "mp4-h264": ["normal"], "webm-vp9": ["normal", "deep", "hlg", "pq"] }) }')
        t.settle()
        t.eq(form.options().colors, undefined, "a normal file is the default")
        form.presetIndex = 1
        t.same(form.colorOptions.map(function (c) { return c.value }), ["normal", "deep"], "HDR is not offered for a normal project")
        form.hdrProject = true
        t.eq(form.options().colors, "hlg", "an HDR project is exported as HLG")
        form.alsoNormal = true
        t.eq(form.options().also_normal, true, "with a normal version if wanted")
        form.pickedColors = "deep"
        t.same([form.options().colors, form.options().also_normal], ["deep", undefined], "which only HDR files have")
        form.pickedColors = ""
        form.presetIndex = 0
        t.settle()
        t.eq(form.options().colors, undefined, "a format without HDR gets a normal file")
        t.check(findByText(form, "This format cannot keep the HDR of the project here; highlights are rolled off. HDR works with WebM.") !== null, "and the form says so and names one that works")
        form.presetIndex = 2
        t.eq(form.options().colors, undefined, "sound has no colours")
        t.clear()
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
    // Panel content must not touch the panel border, and a scroll bar must not appear on a panel that
    // fits: at the sizes of a 1080p laptop at 150% scaling and a 768p laptop at 125%. (A Windows test
    // found text flush against the border and a bar on most panels.)
    function panelEdges() {
        var media = 'Component { MediaPanel { recent: [{ name: "Holiday", folder: "Holiday", path: "/p", exists: true }];'
            + ' assets: [{ id: 7, name: "clip.mp4", kind: "video", duration: 7056000000, missing: false, poster: "" }] } }'
        var details = 'Component { InspectorPanel { inspector: ({ clip: 1, sections: [{ id: "opacity", label: "Opacity", properties: [{ path: "opacity",'
            + ' label: "Opacity", type: "number", value: 1, default: 1, min: 0, max: 1, step: 0.01, options: [], keyframable: false, keyframed: false, key_here: false }] }] }) } }'
        var sizes = [[1280, 720, "desktop"], [1093, 614, "desktop"], [1000, 700, "tablet"]]
        for (var i = 0; i < sizes.length; i++) {
            t.setClass(sizes[i][2])
            var s = shell(sizes[i][0], sizes[i][1])
            s.mediaSlot = t.component(media, s)
            s.detailsSlot = t.component(details, s)
            t.settle()
            var label = sizes[i][0] + "x" + sizes[i][1]
            var hosts = itemsWith(s, function (it) { return it.emptyTitle !== undefined && it.slot !== undefined })
            t.check(hosts.length >= 1, label + ": the panels host their slots")
            for (var h = 0; h < hosts.length; h++) {
                var panel = hosts[h].parent
                var touching = touchingEdges(panel)
                t.same(touching, [], label + ": panel content keeps " + Theme.space1 + " px off the border: " + touching.join("; "))
                var bars = itemsWith(panel, function (it) { return it.overflows !== undefined && it.engaged !== undefined })
                for (var b = 0; b < bars.length; b++) {
                    var view = bars[b].parent
                    if (view.width <= 0 || view.height <= 0)
                        continue
                    t.eq(bars[b].overflows, bars[b].horizontal ? view.contentWidth - view.width > 2 : view.contentHeight - view.height > 2,
                         label + ": a panel shows a scroll bar only when it does not fit: " + view.contentHeight + " in " + view.height)
                }
            }
            t.clear()
        }
        t.setClass("desktop")
        var sa = t.make('ScrollArea { x: 20; y: 20; width: 300; height: 200.4; Rectangle { width: 280; height: 200.9; color: "gray" } }')
        t.settle()
        var fitting = itemsWith(sa, function (it) { return it.overflows !== undefined && it.visible })
        t.check(fitting.length > 0 && fitting[0].size < 1 && !fitting[0].overflows, "less than 2 px of overflow draws no scroll bar")
        t.clear()
        sa = t.make('ScrollArea { x: 20; y: 20; width: 300; height: 200; Rectangle { width: 280; height: 1000; color: "gray" } }')
        t.settle()
        var overflowing = itemsWith(sa, function (it) { return it.overflows !== undefined && it.visible })
        t.check(overflowing.length > 0 && overflowing[0].overflows, "content taller than the viewport draws a scroll bar")
        t.clear()
    }
    // A bar is there while it is of use, is dragged from where it is seen, and covers no content.
    function scrollBars() {
        t.setClass("desktop")
        var away = Qt.point(600, 400)
        t.move(away)
        var isBar = function (it) { return it.overflows !== undefined && it.visible }
        var sa = t.make('ScrollArea { x: 20; y: 20; width: 300; height: 200; Interactive { property int hits: 0; name: "Content"; width: 300; height: 1000; onActivated: hits++ } }')
        t.pause(1200)
        var bar = itemsWith(sa, isBar)[0]
        t.eq(bar.contentItem.opacity, 0, "a surface left alone shows no scroll bar")
        t.move(t.at(sa, 100, 100))
        t.pause()
        t.eq(bar.contentItem.opacity, 1, "the pointer over the content shows the scroll bar")
        t.drag(t.at(bar, bar.width - 4, 20), t.at(bar, bar.width - 4, 100))
        t.check(sa.contentY > 100, "the scroll bar drags the content: " + sa.contentY)
        t.move(away)
        t.pause(1200)
        t.eq(bar.contentItem.opacity, 0, "the scroll bar goes when the pointer leaves")
        sa.forceActiveFocus()
        t.key(Qt.Key_Home)
        t.pause()
        t.eq(sa.contentY, 0, "Home scrolls to the start")
        t.eq(bar.contentItem.opacity, 1, "scrolling with the keyboard shows the scroll bar")
        t.clear()
        sa = t.make('ScrollArea { x: 20; y: 20; width: 300; height: 200; Interactive { property int hits: 0; name: "Content"; width: 300; height: 200; onActivated: hits++ } }')
        t.settle()
        t.click(t.at(sa, 296, 100))
        t.eq(itemsWith(sa, function (it) { return it.hits !== undefined })[0].hits, 1, "content that fits is pressed up to its edge")
        t.clear()
        var many = 'Array.from({ length: 40 }, (_, i) => ({ id: "e" + i, name: "Effect " + i }))'
        var grid = t.make('OptionGrid { x: 20; y: 20; width: 300; height: 300; model: ' + many + ' }')
        t.settle()
        bar = itemsWith(grid, isBar)[0]
        var tiles = itemsWith(grid, function (it) { return it.stateLayer !== undefined })
        t.check(bar.overflows && tiles.length > 0, "the grid of tiles overflows")
        for (var i = 0; i < tiles.length; i++)
            t.check(t.at(tiles[i], tiles[i].width, 0).x <= t.at(bar, 0, 0).x, "tile " + i + " is clear of the scroll bar")
        var columns = grid.columns
        t.near(t.at(tiles[0], 0, 0).x, 20, 1, "the first tile begins where the grid does")
        t.near(t.at(tiles[columns - 1], tiles[columns - 1].width, 0).x, 320, columns, "the last tile ends where the grid does")
        t.clear()
        // A panel that keeps a lane for its bar has the same space at both sides.
        var panel = t.make('Item { x: 20; y: 20; width: 288; height: 300; SlotHost { slot: SmartPanel { hasClip: true } } }')
        t.settle()
        itemsWith(panel, function (it) { return it.variant !== undefined && it.visible }).forEach(function (button) {
            var left = button.mapToItem(panel, 0, 0).x
            t.near(left, Theme.pad, 0.5, "the left inset of " + button.text)
            t.near(panel.width - left - button.width, Theme.pad, 0.5, "the right inset of " + button.text)
        })
        t.clear()
        // Labels of very different lengths stay inside of the control.
        var uneven = t.make('Segmented { x: 20; y: 20; width: 300; model: [{ value: 0, label: "On the web" }, { value: 1, label: "A program on this computer" }] }')
        t.settle()
        var segments = itemsWith(uneven, function (it) { return it.stateLayer !== undefined })
        t.check(segments[0].width + segments[1].width <= 301, "the segments fit: " + segments[0].width + " + " + segments[1].width)
        t.check(segments.every(function (segment) { return segment.width >= segment.implicitWidth }), "no label is cut")
        t.clear()
    }
    function itemsWith(root, test) {
        var found = []
        function walk(it) {
            if (test(it))
                found.push(it)
            for (var i = 0; i < it.children.length; i++)
                walk(it.children[i])
        }
        walk(root)
        return found
    }
    // Visible text and buttons of a panel body closer than Theme.space1 to the panel's left, right or bottom edge.
    function touchingEdges(panel) {
        var bad = []
        function walk(it) {
            if (!it.visible || !(it.width > 0) || !(it.height > 0))
                return
            var kind = String(it).split("(")[0]
            if (kind.indexOf("Txt_") === 0 || kind.indexOf("Btn_") === 0) {
                var p = it.mapToItem(panel, 0, 0)
                if (p.x < Theme.space1 || p.x + it.width > panel.width - Theme.space1 || p.y + it.height > panel.height - Theme.space1)
                    bad.push(kind + (it.text ? " \"" + it.text + "\"" : "") + " at " + Math.round(p.x) + "," + Math.round(p.y)
                             + " " + Math.round(it.width) + "x" + Math.round(it.height))
            }
            for (var i = 0; i < it.children.length; i++)
                walk(it.children[i])
        }
        for (var i = 0; i < panel.children.length; i++)
            walk(panel.children[i])
        return bad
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
        t.click(t.at(affordance))
        t.pause()
        t.key(Qt.Key_End, 0, "")
        t.key(Qt.Key_3, 0, "3")
        t.click(t.at(findByAccessibleName(s.Overlay.overlay, "Rename")))
        t.settle()
        t.eq(s.log.length, 2, "the button renames as well as Enter does")
        t.click(t.at(affordance))
        t.pause()
        t.key(Qt.Key_Escape)
        t.pause()
        t.check(names(s).indexOf("Project name") < 0, "one Esc closes the rename dialog")
        t.eq(s.log.length, 2, "and renames nothing")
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

    // Edits of a crashed session wait until they are recovered or discarded: the bar says so on every layout.
    function waitingEdits() {
        var classes = [["desktop", 1280, 800], ["tablet", 960, 700], ["phone", 390, 844]]
        for (var i = 0; i < classes.length; i++) {
            t.setClass(classes[i][0])
            var s = shell(classes[i][1], classes[i][2])
            t.check(findByName(s, "Recover the edits") === null, classes[i][0] + ": no bar without waiting edits")
            s.recoverRequested.connect(function () { s.log.push("recover") })
            s.recoveryDiscardRequested.connect(function () { s.log.push("discard") })
            s.waitingEdits = 3
            t.pause()
            var recover = findByName(s, "Recover the edits"), discard = findByName(s, "Discard the edits")
            t.check(recover !== null && discard !== null, classes[i][0] + ": the bar offers both")
            t.click(t.at(recover))
            t.click(t.at(discard))
            t.same(s.log, ["recover", "discard"], classes[i][0] + ": and both reach the host")
            t.check(s.timeline.height >= Theme.rulerHeight + Theme.trackHeight, classes[i][0] + ": the timeline stays in view")
            s.waitingEdits = 0
            t.settle()
            t.check(findByName(s, "Recover the edits") === null, classes[i][0] + ": the bar goes when they are dealt with")
            t.clear()
        }
        t.setClass("desktop")
    }

    function findWhere(root, pred) {
        var found = null
        function walk(it) {
            if (found) return
            if (pred(it)) {
                found = it
                return
            }
            for (var i = 0; i < it.children.length; i++) walk(it.children[i])
        }
        walk(root)
        return found
    }
    function findText(root, prefix) {
        return findWhere(root, function (it) { return it.visible && it.width > 0 && String(it.Accessible.name).indexOf(prefix) === 0 })
    }
    function shownRow(root, title) {
        return findWhere(root, function (it) { return it.title === title && it.visible && it.width > 0 })
    }
    function licenceCatalog(installed) {
        return { installed: installed, error: "", target: "aarch64-apple-darwin", components: [
            { name: "FFmpeg", version: "9.1", license: "LGPL-2.1-or-later", kind: "library", source: "https://ffmpeg.org", files: ["ffmpeg/COPYING.LGPLv2.1"] },
            { name: "Inter", version: "4.0", license: "OFL-1.1", kind: "font", source: "https://rsms.me/inter", files: ["inter/OFL.txt"] },
            { name: "Qt", version: "6.9.3", license: "LGPL-3.0-only", kind: "library", source: "https://www.qt.io", files: ["qt/LICENSE.txt"] }
        ] }
    }
    function licencesDialog(installed) {
        var d = t.make("LicencesDialog {}")
        d.catalog = licenceCatalog(installed)
        d.readText = function (file) { return "text of " + file }
        d.open()
        t.pause()
        return d
    }

    // The Licences entry asks the host for the dialog. Desktop: the list filters, a row opens its text
    // beside the list, Escape closes. Phone: the dialog docks full-window, one pane at a time; Back
    // returns to the list and Escape closes from the list.
    function licences() {
        t.setClass("desktop")
        var s = shell(1280, 800)
        s.log = []
        s.licencesRequested.connect(function () { s.log.push("licences") })
        s.projectMenuPicked("licences")
        t.same(s.log, ["licences"], "the Licences entry asks the host to open the dialog")
        t.clear()
        licencesDesktop()
        licencesPhone()
    }
    function licencesDesktop() {
        t.setClass("desktop")
        var d = licencesDialog(true)
        t.check(d.opened, "desktop: the dialog opens")
        t.check(!d.docked, "desktop: the dialog is an overlay, not docked")
        t.near(d.width, t.width - 2 * Theme.space4, 1, "desktop: the overlay is inset from the window")
        t.check(findText(d.contentItem, "The full licence folder") === null, "an installed folder shows no notice")
        t.check(findByName(d.contentItem, "Close licences") !== null, "the dialog has a named Close button")
        t.check(findByAccessibleName(d.contentItem, "Licence text") !== null, "desktop: the text pane sits beside the list")
        var search = findByName(d.contentItem, "Search licences")
        t.check(search !== null, "the search field is named")
        t.same(d.shown.map(function (c) { return c.name }), ["FFmpeg", "Inter", "Qt"], "all components are listed")
        search.forceActiveFocus()
        "ffm".split("").forEach(function (ch) { t.key(Qt["Key_" + ch.toUpperCase()], 0, ch) })
        t.same(d.shown.map(function (c) { return c.name }), ["FFmpeg"], "typing filters the list")
        for (var i = 0; i < 3; i++) t.key(Qt.Key_Backspace, 0, "")
        t.eq(d.query, "", "clearing the search restores the list")
        t.click(t.at(shownRow(d.contentItem, "Inter")))
        t.eq(d.current ? d.current.name : "", "Inter", "a row click selects the component")
        t.same(d.licenceText, "== inter/OFL.txt ==\n\ntext of inter/OFL.txt", "the selected component shows its licence text")
        t.check(shownRow(d.contentItem, "Inter").checked, "the selected row is marked")
        d.catalog = { installed: true, error: "qt/LICENSE.txt is missing", components: d.catalog.components }
        t.check(findText(d.contentItem, "The licence folder could not be read. qt/LICENSE.txt is missing") !== null, "a broken folder says why, even when the embedded copy is served")
        t.key(Qt.Key_Escape)
        t.pause()
        t.check(!d.opened, "desktop: Escape closes the dialog")
    }
    function licencesPhone() {
        t.setClass("phone")
        var d = licencesDialog(false)
        t.check(d.opened && d.docked, "phone: the dialog opens docked")
        t.near(d.width, t.width, 1, "phone: the dialog spans the window width")
        t.near(d.height, t.height, 1, "phone: the dialog spans the window height")
        t.check(findText(d.contentItem, "The full licence folder is not installed") !== null, "phone: a missing folder says so")
        t.check(!d.showText, "phone: the list comes first")
        t.tap(t.at(shownRow(d.contentItem, "Qt")))
        t.pause()
        t.check(d.showText && d.current.name === "Qt", "phone: tapping a row shows its text alone")
        t.tap(t.at(findByName(d.contentItem, "Back to licence list")))
        t.pause()
        t.check(!d.showText && d.opened, "phone: Back returns to the list and keeps the dialog open")
        var lv = findByAccessibleName(d.contentItem, "Licence components")
        lv.forceActiveFocus()
        var highlighted = d.shown[lv.currentIndex].name
        t.key(Qt.Key_Return)
        t.pause()
        t.check(d.showText && d.current.name === highlighted, "phone: Return opens the highlighted component")
        t.key(Qt.Key_Back)
        t.pause()
        t.check(!d.showText && d.opened, "phone: the Back key returns to the list")
        t.key(Qt.Key_Escape)
        t.pause()
        t.check(!d.opened, "phone: Escape closes the dialog from the list")
    }

    // 500 messages: only the rows on screen exist, and a word that arrives leaves the others alone.
    function longChat() {
        t.setClass("desktop")
        var store = t.make('ChatStore {}')
        var items = []
        for (var i = 0; i < 500; i++)
            items.push(i % 2 ? { index: i, kind: "answer", blocks: [{ kind: "paragraph", text: "Answer <b>" + i + "</b>" }] }
                             : { index: i, kind: "user", text: "Message " + i, pictures: 0 })
        store.apply(JSON.stringify({ reset: true, count: 500, items: items }))
        var view = t.make('ChatView { width: 400; height: 600; status: ({ ready: "ready", working: true, mode: "edit", tokens: 0 }) }')
        view.store = store
        t.settle()
        t.eq(view.list.count, 500, "every message is there")
        t.check(view.list.contentItem.children.length < 60, "only rows near the screen exist: " + view.list.contentItem.children.length)
        t.check(view.list.atYEnd, "the chat opens at its end")
        var last = view.list.itemAtIndex(499), before = view.list.itemAtIndex(498)
        t.check(last !== null && before !== null, "the last messages are drawn")
        store.apply(JSON.stringify({ reset: false, count: 500, items: [{ index: 499, kind: "answer", blocks: [{ kind: "paragraph", text: "More" }] }] }))
        t.settle()
        t.check(view.list.itemAtIndex(498) === before && view.list.itemAtIndex(499) === last, "a word that arrives makes no row anew")
        t.eq(last.item.blocks[0].text, "More", "the word is shown")
        view.list.positionViewAtBeginning()
        view.atEnd = false
        store.apply(JSON.stringify({ reset: false, count: 501, items: [{ index: 500, kind: "note", note: "shortened" }] }))
        t.settle()
        t.check(view.list.atYBeginning, "a new message does not pull the reader away")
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
