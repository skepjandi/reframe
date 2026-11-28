pragma Singleton
import QtQuick

// Remembered pane sizes, keyed by SplitPane.storeKey. Pure data: the app persists `json` (main.qml
// binds it to QtCore Settings); tests and the gallery leave it in memory.
QtObject {
    id: root

    property var sizes: ({})
    signal saved(string key)

    function get(key) {
        var v = sizes[key]
        return (v === undefined) ? [] : v
    }
    function set(key, values) {
        var next = Object.assign({}, sizes)
        next[key] = values
        sizes = next
        saved(key)
    }
    function toJson() {
        return JSON.stringify(sizes)
    }
    // Restores from `toJson`; garbage is ignored and keeps the current sizes. Returns success.
    function fromJson(text) {
        try {
            var parsed = JSON.parse(text)
            if (parsed === null || typeof parsed !== "object" || Array.isArray(parsed))
                return false
            sizes = parsed
            return true
        } catch (e) {
            return false
        }
    }
}
