pragma Singleton
import QtQuick

// Where the desktop window goes. Rectangles are {x, y, width, height}; `screens` are the parts of the
// screens that a window can use.
QtObject {
    readonly property size preferred: Qt.size(1440, 900)
    // the title bar and the frame, which count towards the screen but not towards the window's size
    readonly property int frame: 40

    // The size of the first start. A window that would not fit fills the screen.
    function first(screen) {
        var width = Math.min(preferred.width, screen.width), height = Math.min(preferred.height, screen.height - frame)
        return { width: width, height: height, maximized: width < preferred.width || height < preferred.height }
    }
    function parse(text) {
        try {
            var place = JSON.parse(text)
            return place !== null && place.width > 0 && place.height > 0 ? place : null
        } catch (error) {
            return null
        }
    }
    // The place written down at the last close, or null when that is not on a screen any more.
    function restored(text, screens, leastWidth, leastHeight) {
        var place = parse(text)
        if (place === null)
            return null
        var known = typeof place.x === "number" && typeof place.y === "number"
        var screen = known ? screens.filter(function (s) {
            // enough of the title bar to take hold of
            var shown = Math.min(place.x + place.width, s.x + s.width) - Math.max(place.x, s.x)
            return shown >= Math.min(200, place.width) && place.y >= s.y && place.y <= s.y + s.height - 2 * frame
        })[0] : screens[0]
        if (screen === undefined)
            return null
        var out = { width: Math.max(leastWidth, Math.min(place.width, screen.width)),
                    height: Math.max(leastHeight, Math.min(place.height, screen.height - frame)),
                    maximized: place.maximized === true }
        if (known) {
            out.x = place.x
            out.y = place.y
        }
        return out
    }
}
