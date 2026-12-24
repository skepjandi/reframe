import QtQuick

// A clip's audio waveform, one bar per pixel at any zoom. The editor draws it from the peaks of the
// media file: `base` is the provider URL for the clip (image://waveforms/...), and this view adds
// the part, the size and the colour. A clip can be far wider than the window, so it is drawn as
// tiles, and only those between `viewFrom` and `viewTo` exist. Decorative: the owning clip names
// itself.
Item {
    id: root
    property url base: ""
    property color color: Theme.text
    // What the window shows of the clip, in this item's pixels.
    property real viewFrom: 0
    property real viewTo: width

    readonly property int bars: Math.max(1, Math.floor(width))
    readonly property int tile: 1024
    readonly property int first: Math.max(0, Math.floor(viewFrom / tile))
    readonly property int count: base == "" || width <= 0 || height <= 0 ? 0
            : Math.max(0, Math.ceil(Math.min(bars, viewTo) / tile) - first)
    clip: true
    Accessible.ignored: true

    Repeater {
        model: root.count
        delegate: Image {
            required property int index
            readonly property int from: (root.first + index) * root.tile
            readonly property int shown: Math.min(root.tile, root.bars - from)
            x: from
            width: shown
            height: root.height
            source: shown > 0 ? root.base + "/" + from + "/" + shown + "/" + root.bars + "/"
                                + Math.floor(root.height) + "/" + Format.hex(root.color).substr(1) : ""
            asynchronous: true
            // The old picture stays until the new one is there, so zooming does not flicker.
            retainWhileLoading: true
        }
    }
}
