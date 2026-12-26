import QtQuick

// Where one looks at a picture: how large it is shown and which point of it is in the middle. It draws
// nothing and changes nothing of the picture.
// Properties: stage (the room in units of the window), picture (its size in pixels), density (pixels of the
//   screen per unit). `zoom` is pixels of the screen per pixel of the picture, 0 for as large as fits.
//   Read-only: shown (the zoom that is used), scale (units per pixel), place (the picture in the stage).
QtObject {
    id: root
    property size stage: Qt.size(0, 0)
    property size picture: Qt.size(0, 0)
    property real density: 1
    property real zoom: 0
    property real middleX: 0.5
    property real middleY: 0.5

    readonly property real least: 0.05
    readonly property real most: 64
    readonly property real margin: Theme.phone ? 0 : Theme.space5
    readonly property bool there: stage.width > 0 && stage.height > 0 && picture.width > 0 && picture.height > 0
    readonly property real fitting: !there ? 1 : Math.min(most, density * Math.min(Math.max(1, stage.width - 2 * margin) / picture.width,
                                                                                  Math.max(1, stage.height - 2 * margin) / picture.height))
    readonly property real shown: zoom > 0 ? zoom : fitting
    readonly property real scale: shown / density
    readonly property rect place: {
        var width = picture.width * scale, height = picture.height * scale
        // On whole pixels of the screen, so that a picture at 100% is not blurred.
        var whole = function (at) { return Math.round(at * density) / density }
        return Qt.rect(whole(stage.width / 2 - middleX * width), whole(stage.height / 2 - middleY * height), width, height)
    }

    function _hold(share) { return Math.max(0, Math.min(1, share)) }
    function fit() {
        zoom = 0
        middleX = middleY = 0.5
    }
    // Zooms so that what is under (x, y) of the stage stays there; without a point, what is in the middle.
    function zoomTo(level, x, y) {
        if (!there)
            return
        var next = Math.max(least, Math.min(most, level))
        if (x === undefined) { // about the middle, which `place` only shows to the nearest pixel
            zoom = next
            return
        }
        var at = Qt.point((x - place.x) / place.width, (y - place.y) / place.height)
        zoom = next
        var width = picture.width * next / density, height = picture.height * next / density
        middleX = _hold(at.x + (stage.width / 2 - x) / width)
        middleY = _hold(at.y + (stage.height / 2 - y) / height)
    }
    function zoomBy(factor, x, y) { zoomTo(shown * factor, x, y) }
    function pan(dx, dy) {
        if (!there)
            return
        var x = middleX - dx / place.width, y = middleY - dy / place.height
        zoom = shown
        middleX = _hold(x)
        middleY = _hold(y)
    }
    // All of a part of the picture, given in its pixels, with room around it.
    function show(x, y, width, height) {
        if (!there)
            return
        var room = 0.8 * density * Math.min(stage.width / Math.max(1, width), stage.height / Math.max(1, height))
        zoom = Math.max(least, Math.min(most, room))
        middleX = _hold((x + width / 2) / picture.width)
        middleY = _hold((y + height / 2) / picture.height)
    }
    // The part of the picture that can be seen, for the session's `look_at`. Null when there is none.
    function part() {
        if (!there)
            return null
        var from = function (at) { return Math.max(0, Math.floor(at * density + 0.001)) }
        var left = from(place.x), top = from(place.y)
        var right = Math.min(Math.round(stage.width * density), Math.ceil((place.x + place.width) * density - 0.001))
        var bottom = Math.min(Math.round(stage.height * density), Math.ceil((place.y + place.height) * density - 0.001))
        if (right <= left || bottom <= top)
            return null
        return { x: (left / density - place.x) / scale, y: (top / density - place.y) / scale,
                 scale: shown, width: right - left, height: bottom - top }
    }
    function state() { return { zoom: zoom, x: middleX, y: middleY } }
    function restore(state) {
        zoom = state ? state.zoom : 0
        middleX = state ? state.x : 0.5
        middleY = state ? state.y : 0.5
    }
}
