import QtQuick

// The chat as rows. `apply` takes the changes the editor object publishes, so that a word that
// arrives replaces one row and leaves the others, and their delegates, alone.
QtObject {
    id: root
    readonly property ListModel rows: ListModel {}
    // what is typed and not sent yet; it outlives a switch of the workspace
    property string draft: ""
    // spoken by the screen reader: a finished answer or a question, never single words
    signal announced(string text)

    function apply(json) {
        var delta = JSON.parse(json)
        if (delta.reset)
            rows.clear()
        for (var i = 0; i < delta.items.length; i++) {
            var item = delta.items[i]
            var row = { entry: JSON.stringify(item) }
            if (item.index < rows.count)
                rows.set(item.index, row)
            else
                rows.append(row)
            if (!delta.reset && item.kind === "ask" && item.answer === null)
                announced(qsTr("The agent asks for your answer"))
            else if (!delta.reset && item.kind === "end")
                announced(ChatText.outcome(item.outcome))
        }
    }
}
