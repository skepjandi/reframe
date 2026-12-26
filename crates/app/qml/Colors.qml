pragma Singleton
import QtQuick

// What colour fields need from the host: taking a colour from the picture, and the colours of the project.
// The host sets `pickable` (there is a picture to be seen) and `used` (returns "#rrggbbaa" texts), and
// while `asking` lets the user point at the picture and then calls give(hex) or cancel().
QtObject {
    id: root
    property bool pickable: false
    property var used: function () { return [] }
    readonly property bool asking: _answer !== null
    property var _answer: null

    function ask(answer) { _answer = answer }
    function give(hex) {
        var answer = _answer
        _answer = null
        if (answer !== null)
            answer(hex)
    }
    function cancel() { _answer = null }
}
