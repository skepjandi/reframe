pragma Singleton
import QtQuick

// Lucide icons (ISC) by name. The SVG text comes from the generated IconData registry; `uri` tints
// it by replacing `currentColor`, so icons follow theme tokens with no shader (works on the software
// backend too).
QtObject {
    id: root
    property var _cache: ({})

    readonly property var names: Object.keys(IconData.svg).sort()

    function has(name) {
        return IconData.svg[name] !== undefined
    }
    // data: URI for `name` stroked with `color`; "" for an unknown name.
    function uri(name, color) {
        var tint = Format.hex(Qt.color(color))
        var key = name + tint
        var hit = _cache[key]
        if (hit !== undefined)
            return hit
        var svg = IconData.svg[name]
        if (svg === undefined)
            return ""
        var out = "data:image/svg+xml;utf8,"
                + encodeURIComponent(svg.replace(/currentColor/g, tint))
        _cache[key] = out
        return out
    }
}
