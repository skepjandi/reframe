import QtQuick
import QtQuick.Controls
import org.reframe.app

// The scripted UI session (`reframe-app --selftest-ui`, run offscreen by `cargo test`): builds every
// component, drives the three layout classes with synthesized mouse, touch, wheel and key events,
// and asserts numbers. Each result line is printed as `UITEST ...`; the process exits with the
// number of failures (0 = pass). The groups live in the Test*.qml files and get this window as `t`.
ApplicationWindow {
    id: t
    visible: true
    width: 1280
    height: 800
    color: Theme.ground
    title: "reframe UI self-test"

    UiDriver { id: driver }
    property int passed: 0
    property int failed: 0
    readonly property alias drv: driver
    // where test components live
    readonly property alias stage: stageItem
    Item { id: stageItem; anchors.fill: parent }

    // ---- assertions ----------------------------------------------------------------------------
    function check(ok, message) {
        if (ok) {
            passed++
        } else {
            failed++
            driver.report("FAIL " + message)
        }
    }
    function eq(actual, expected, message) {
        check(actual === expected, message + ": got " + JSON.stringify(actual) + ", want " + JSON.stringify(expected))
    }
    function near(actual, expected, tolerance, message) {
        check(Math.abs(actual - expected) <= tolerance,
              message + ": got " + actual + ", want " + expected + " +/- " + tolerance)
    }
    // The order of keys differs between versions of Qt.
    function sorted(value) {
        if (Array.isArray(value))
            return value.map(sorted)
        if (value === null || typeof value !== "object")
            return value
        var out = {}
        Object.keys(value).sort().forEach(function (key) { out[key] = sorted(value[key]) })
        return out
    }
    function same(actual, expected, message) {
        // Lists that come from C++ are plain ones only after this.
        var plain = function (value) { return value === undefined ? value : JSON.stringify(sorted(JSON.parse(JSON.stringify(value)))) }
        eq(plain(actual), plain(expected), message)
    }

    // ---- helpers ----------------------------------------------------------------------------------
    function make(code, parent) {
        try {
            return Qt.createQmlObject("import QtQuick\nimport QtQuick.Controls\nimport org.reframe.app\n" + code,
                                      parent || stageItem, "selftest")
        } catch (e) {
            throw new Error("failed to create test QML `" + code.slice(0, 180) + "`: " + e)
        }
    }
    // a Component built from source (a Component cannot be the root of a QML document)
    function component(code, parent) {
        return make("Item { property Component c: " + code + " }", parent).c
    }
    // every visible item containing the window point, topmost last (debug aid)
    function stack(p) {
        var out = []
        ;(function walk(it) {
            if (!it.visible) return
            var q = it.mapFromItem(null, p.x, p.y)
            if (q.x >= 0 && q.y >= 0 && q.x <= it.width && q.y <= it.height)
                out.push(String(it).split("(")[0] + (it.name ? "[" + it.name + "]" : "") + (it.z ? "z" + it.z : ""))
            for (var i = 0; i < it.children.length; i++) walk(it.children[i])
        })(contentItem)
        return out
    }
    function destroyStageChildren() {
        for (var i = stageItem.children.length - 1; i >= 0; i--)
            stageItem.children[i].destroy()
    }
    // The texts that are visible inside an item.
    function texts(item) {
        var found = item.visible && typeof item.text === "string" ? [item.text] : []
        for (var i = 0; item.visible && i < item.children.length; i++)
            found = found.concat(texts(item.children[i]))
        return found
    }
    function clear() {
        destroyStageChildren()
        settle()
    }
    function settle() {
        driver.settle()
    }
    // run the event loop long enough for transitions (popups fade in 120-160 ms)
    function pause(ms) {
        driver.wait(ms === undefined ? 300 : ms)
    }
    // the window position of a point inside `item`
    function at(item, x, y) {
        return item.mapToItem(null, x === undefined ? item.width / 2 : x, y === undefined ? item.height / 2 : y)
    }
    function press(p, button, mods) { driver.mouse(0, p.x, p.y, button || 1, mods || 0) }
    function release(p, button, mods) { driver.mouse(1, p.x, p.y, button || 1, mods || 0) }
    function move(p) { driver.mouse(2, p.x, p.y, 0, 0) }
    function click(p, mods) {
        move(p)
        press(p, 1, mods)
        release(p, 1, mods)
        settle()
    }
    // press at `from`, move through the drag threshold in steps to `to`, optionally release
    function drag(from, to, holdOpen, mods) {
        move(from)
        press(from, 1, mods)
        settle()
        var steps = 6
        for (var i = 1; i <= steps; i++) {
            driver.mouse(2, from.x + (to.x - from.x) * i / steps, from.y + (to.y - from.y) * i / steps, 1, mods || 0)
            settle()
        }
        if (!holdOpen) {
            release(to, 1, mods)
            settle()
        }
    }
    function tap(p) {
        driver.touch(0, 1, p.x, p.y)
        driver.touch(2, 1, p.x, p.y)
        settle()
    }
    function touchDrag(from, to) {
        driver.touch(0, 1, from.x, from.y)
        for (var i = 1; i <= 6; i++)
            driver.touch(1, 1, from.x + (to.x - from.x) * i / 6, from.y + (to.y - from.y) * i / 6)
        driver.touch(2, 1, to.x, to.y)
        settle()
    }
    function key(code, mods, text) {
        driver.key(0, code, mods || 0, text || "")
        driver.key(1, code, mods || 0, text || "")
        settle()
    }
    function setClass(name) {
        if (name === "desktop") {
            LayoutClass.touchPrimary = false
            width = 1280
        } else if (name === "tablet") {
            LayoutClass.touchPrimary = false
            width = 960
        } else {
            LayoutClass.touchPrimary = true
            width = 480
        }
        LayoutClass.windowWidth = width
        settle()
    }

    // ---- the run -----------------------------------------------------------------------------------
    property var groups: []
    function runGroup(name, body) {
        var before = failed
        try {
            body()
        } catch (e) {
            failed++
            driver.report("FAIL " + name + " threw: " + e + (e.stack ? "\n" + e.stack : ""))
        }
        clear()
        driver.report((failed === before ? "ok   " : "FAIL ") + name)
    }
    function runAll() {
        driver.captureLog()
        requestActivate()
        settle()
        Format.point = "." // the tests compare texts, whatever the region of this computer
        runGroup("foundation", foundation.run)
        runGroup("components", components.run)
        runGroup("timeline", timeline.run)
        runGroup("shell", shell.run)
        runGroup("window", windowFrame.run)
        runGroup("languages", languages.run)
        var log = driver.log()
        check(log === "", "Qt logged warnings:\n" + log)
        driver.report("RESULT passed=" + passed + " failed=" + failed)
        Qt.exit(failed === 0 ? 0 : 1)
    }
    TestFoundation { id: foundation; t: t }
    TestComponents { id: components; t: t }
    TestTimeline { id: timeline; t: t }
    TestShell { id: shell; t: t }
    TestWindow { id: windowFrame; t: t }
    TestLanguages { id: languages; t: t }

    Component.onCompleted: Qt.callLater(runAll)
}
