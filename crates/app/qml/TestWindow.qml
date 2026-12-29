import QtQuick
import QtQuick.Controls
import org.reframe.app

// The window's frame on each desktop system: the top bar leaves room for the window's buttons, and ours
// minimize, maximize and close, under a dialog too.
QtObject {
    property var t

    function run() {
        var os = WindowChrome.os
        ;["osx", "windows", "linux"].forEach(room)
        noFrame()
        buttons()
        bar()
        wheel()
        WindowChrome.os = os
        WindowChrome.fullScreen = false
        WindowChrome.nativeButtons = Qt.size(0, 0)
        t.setClass("desktop")
    }
    function controls() {
        return JSON.parse(t.drv.a11yScan())
    }
    function named(item, name) {
        if (item.name === name)
            return item
        for (var i = 0; i < item.children.length; i++) {
            var found = named(item.children[i], name)
            if (found !== null)
                return found
        }
        return null
    }
    function room(os) {
        WindowChrome.os = os
        WindowChrome.nativeButtons = os === "osx" ? Qt.size(92, 52) : Qt.size(0, 0)
        ;["desktop", "tablet"].forEach(function (layout) {
            t.setClass(layout)
            var s = t.make('EditorShell { width: ' + t.width + '; height: 700; canExport: true; projectName: "A project with a rather long name that has to give way to the rest" }')
            t.settle()
            var bar = WindowChrome.height, left = os === "osx" ? 92 : 0, right = t.width - (os === "osx" ? 0 : 3 * Theme.windowButtonWidth)
            ;["Rename project", "Workspace", "More actions", "Export"].forEach(function (name) {
                var item = named(s, name)
                var from = t.at(item, 0, 0), to = t.at(item, item.width, item.height)
                t.check(from.x >= left && to.x <= right && from.y >= 0 && to.y <= bar, os + ", " + layout + ": " + name + " is clear of the window's buttons")
            })
            t.near(t.at(named(s, "Export")).y, bar / 2, 0.5, os + ", " + layout + ": the bar's content is centred like the window's buttons")
            WindowChrome.fullScreen = true
            t.settle()
            t.near(t.at(named(s, "Export"), named(s, "Export").width).x, t.width - Theme.space2, 0.5, os + ", " + layout + ": no room is kept in full screen")
            WindowChrome.fullScreen = false
            t.clear()
        })
    }
    function noFrame() {
        WindowChrome.os = "ios"
        t.eq(WindowChrome.height + WindowChrome.leftInset + WindowChrome.rightInset, 0, "a phone has no window frame")
        t.eq(WindowChrome.flags, Qt.Window, "and asks for none")
    }
    function wheel() {
        WindowChrome.os = "linux"
        t.setClass("desktop")
        var box = t.make('Item { width: 400; height: 400; property alias rows: rows; WindowFrame {}'
                         + ' Popup { x: 20; y: 80; width: 200; height: 200; modal: true; visible: true;'
                         + ' contentItem: Flickable { id: rows; contentHeight: 2000; Rectangle { width: 100; height: 2000 } } } }')
        t.pause()
        t.drv.wheel(100, 180, 0, -240, 0)
        t.pause()
        t.check(box.rows.contentY > 0, "the wheel reaches a dialog under the window's frame")
        t.clear()
    }
    function buttons() {
        WindowChrome.os = "linux"
        t.setClass("desktop")
        var frame = t.make("WindowFrame { }")
        t.settle()
        var closings = 0
        function keepOpen(close) {
            closings++
            close.accepted = false
        }
        t.closing.connect(keepOpen)
        var dialog = t.make('Modal { title: "A question" }')
        ;[false, true].forEach(function (asked) {
            var where = asked ? "under a dialog: " : ""
            if (asked) {
                dialog.open()
                t.pause()
            }
            closings = 0
            t.click(t.at(named(frame, "Maximize window")))
            t.eq(t.visibility, Window.Maximized, where + "maximizes")
            t.check(named(frame, "Maximize window") === null, where + "a maximized window can only be restored")
            t.click(t.at(named(frame, "Restore window")))
            t.eq(t.visibility, Window.Windowed, where + "restores")
            t.click(t.at(named(frame, "Close window")))
            t.eq(closings, 1, where + "closes")
            if (asked) {
                doubleClick(Qt.point(t.width / 2, WindowChrome.height / 2))
                t.eq(t.visibility, Window.Maximized, where + "a double click on the bar maximizes")
                t.showNormal()
                t.settle()
                t.check(dialog.opened, "the dialog stays through all of it")
                t.click(Qt.point(t.width / 2, WindowChrome.height + 20))
                t.pause()
                t.check(!dialog.opened, "a click on the scrim below the bar closes it")
                t.eq(WindowChrome.dialogs, 0, "and the bar is the top bar's again")
            }
        })
        t.closing.disconnect(keepOpen)
        t.check(controls().every(function (e) { return e.name.indexOf(" window") < 0 }), "the window's buttons are not in the tab order")
        dialog.destroy()
        frame.destroy()
        t.settle()
    }
    // A double click on the bar maximizes, one on a button in it does not.
    function doubleClick(p) {
        t.click(p)
        t.drv.mouse(3, p.x, p.y, 1, 0)
        t.settle()
    }
    function bar() {
        WindowChrome.os = "windows"
        t.setClass("desktop")
        var s = t.make('EditorShell { width: ' + t.width + '; height: 700; canExport: true; projectName: "Cut" }')
        t.settle()
        var name = named(s, "Rename project")
        t.check(name.width < 200, "the project's name leaves the bar free to drag")
        doubleClick(t.at(named(s, "Export")))
        t.eq(t.visibility, Window.Windowed, "a double click on Export leaves the window as it is")
        doubleClick(Qt.point(t.at(name, 0).x - 40, WindowChrome.height / 2))
        t.eq(t.visibility, Window.Maximized, "a double click on the bar maximizes")
        t.showNormal()
        t.clear()
    }
}
