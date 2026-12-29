import QtQuick

// Stacks toasts bottom-center of its parent. show(text, kind, actions, stays) adds one that removes
// itself after Theme.toastDuration (errors stay twice as long), or stays until it is dismissed; `actions`
// are the words of its buttons. Of those that stay only the newest few are kept. Signal: actionTriggered(id, index).
Item {
    id: root
    property int count: toasts.count
    // space kept free at the bottom (the phone's toolbar)
    property real bottomInset: 0
    property int _next: 1
    signal actionTriggered(int id, int index)

    readonly property int _mostStaying: 3

    function show(text, kind, actions, stays) {
        var id = _next++
        if (stays === true) {
            var staying = []
            for (var i = 0; i < toasts.count; i++)
                if (toasts.get(i).stays)
                    staying.push(toasts.get(i).id)
            staying.slice(0, Math.max(0, staying.length + 1 - _mostStaying)).forEach(dismiss)
        }
        toasts.append({ id: id, text: text, kind: kind || "info", actions: JSON.stringify(actions || []), stays: stays === true })
        return id
    }
    function dismiss(id) {
        for (var i = 0; i < toasts.count; i++)
            if (toasts.get(i).id === id) {
                toasts.remove(i)
                return
            }
    }
    function clear() {
        toasts.clear()
    }

    anchors.fill: parent
    z: 1000
    ListModel { id: toasts }
    Column {
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.bottom: parent.bottom
        anchors.bottomMargin: Theme.space5 + root.bottomInset
        spacing: Theme.gap
        Repeater {
            model: toasts
            delegate: Toast {
                id: toast
                maxWidth: root.width - 2 * Theme.space4
                // read through `model`: redeclaring `text` as a required property would shadow the
                // Toast's own and leave its content empty
                readonly property int toastId: model.id
                text: model.text
                kind: model.kind
                actions: JSON.parse(model.actions)
                onAction: index => root.actionTriggered(toastId, index)
                onDismissed: root.dismiss(toastId)
                opacity: 0
                Component.onCompleted: opacity = 1
                Behavior on opacity { NumberAnimation { duration: Theme.durationFast } }
                Timer {
                    interval: toast.kind === "error" ? 2 * Theme.toastDuration : Theme.toastDuration
                    running: !model.stays
                    onTriggered: root.dismiss(toast.toastId)
                }
            }
        }
    }
}
