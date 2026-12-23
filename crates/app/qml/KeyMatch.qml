pragma Singleton
import QtQuick

// Names a key event the way the session's keymap does (`crates/session/src/shortcuts.rs`):
// the modifiers Ctrl / Alt / Shift in that order, then one key name, joined with "+". "Ctrl"
// covers both the control key and the Mac command key (Qt reports either as Control or Meta);
// a punctuation key carries its own shift, so Shift is only in the sequence of letters,
// digits and named keys. `action` matches a keymap (id -> sequences, the `shortcuts`
// snapshot's `bindings`) and returns the action's id, or "" when nothing is bound.
// Pure input naming: the bindings themselves come from Rust.
QtObject {
    function sequence(key, modifiers) {
        if (key === Qt.Key_Shift || key === Qt.Key_Control || key === Qt.Key_Alt
                || key === Qt.Key_Meta || key === Qt.Key_AltGr || key === Qt.Key_CapsLock)
            return ""
        var name = keyName(key)
        if (name === "")
            return ""
        // "?" is Shift+/ on most layouts; both spellings are the same binding.
        if (key === Qt.Key_Slash && (modifiers & Qt.ShiftModifier))
            name = "Question"
        var parts = []
        if (modifiers & (Qt.ControlModifier | Qt.MetaModifier))
            parts.push("Ctrl")
        if (modifiers & Qt.AltModifier)
            parts.push("Alt")
        if ((modifiers & Qt.ShiftModifier) && !punctuation(name))
            parts.push("Shift")
        parts.push(name)
        return parts.join("+")
    }

    function action(sequences, key, modifiers) {
        var seq = sequence(key, modifiers)
        if (seq === "" || !sequences)
            return ""
        for (var id in sequences) {
            var bound = sequences[id]
            if (typeof bound === "string") {
                if (bound === seq)
                    return id
            } else if (bound.indexOf(seq) >= 0) {
                return id
            }
        }
        return ""
    }

    function keyName(key) {
        if (key >= Qt.Key_A && key <= Qt.Key_Z)
            return String.fromCharCode(Qt.Key_A + (key - Qt.Key_A))
        if (key >= Qt.Key_0 && key <= Qt.Key_9)
            return String.fromCharCode(Qt.Key_0 + (key - Qt.Key_0))
        switch (key) {
        case Qt.Key_Space: return "Space"
        case Qt.Key_Left: return "Left"
        case Qt.Key_Right: return "Right"
        case Qt.Key_Up: return "Up"
        case Qt.Key_Down: return "Down"
        case Qt.Key_Home: return "Home"
        case Qt.Key_End: return "End"
        case Qt.Key_Delete: return "Delete"
        case Qt.Key_Backspace: return "Backspace"
        case Qt.Key_Plus: return "Plus"
        case Qt.Key_Minus: return "Minus"
        case Qt.Key_Equal: return "Equal"
        case Qt.Key_BracketLeft: return "BracketLeft"
        case Qt.Key_BracketRight: return "BracketRight"
        case Qt.Key_Slash: return "Slash"
        case Qt.Key_Question: return "Question"
        case Qt.Key_Comma: return "Comma"
        case Qt.Key_Period: return "Period"
        case Qt.Key_Semicolon: return "Semicolon"
        case Qt.Key_Apostrophe: return "Apostrophe"
        case Qt.Key_Backslash: return "Backslash"
        default: return ""
        }
    }

    // What is printed on the keys of a sequence: "BracketLeft" is "[", and on a Mac "Ctrl" is the
    // command key and "Backspace" the one labelled delete.
    readonly property bool _apple: Qt.platform.os === "osx" || Qt.platform.os === "ios"
    readonly property var _caps: Object.assign({
        Plus: "+", Minus: "-", Equal: "=", BracketLeft: "[", BracketRight: "]", Slash: "/", Question: "?",
        Comma: ",", Period: ".", Semicolon: ";", Apostrophe: "'", Backslash: "\\"
    }, _apple ? { Ctrl: "Cmd", Alt: "Option", Backspace: "Delete", Delete: "Fn Delete" } : {})
    function caps(sequence) {
        return sequence === "" ? [] : sequence.split("+").map(function (k) { return _caps[k] === undefined ? k : _caps[k] })
    }

    // Key names whose character already implies the shift state.
    function punctuation(name) {
        return ["Plus", "Minus", "Equal", "BracketLeft", "BracketRight", "Slash", "Question",
                "Comma", "Period", "Semicolon", "Apostrophe", "Backslash"].indexOf(name) >= 0
    }
}
