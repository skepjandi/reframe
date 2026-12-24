import QtQuick

// Before an SVG or Lottie file comes in as a graphic: where it is from. Afterwards: what is not as in
// the file. Properties: files (paths), run (an action). Everything goes on the timeline at the playhead.
Modal {
    id: root
    property var files: []
    property var notes: []
    property var run: function (action, args) { return ({ ok: false }) }
    readonly property bool done: notes.length > 0

    title: files.length === 1 ? "Import " + String(files[0]).replace(/^.*[\\/]/, "") : "Import " + files.length + " graphics"
    acceptText: done ? "Done" : "Import"
    rejectText: done ? "" : "Cancel"

    function start(paths) {
        files = paths
        notes = []
        credit.text = ""
        open()
    }
    onAccepted: {
        if (done)
            return
        var told = []
        for (var i = 0; i < files.length; i++) {
            var result = run("import_vector", { path: files[i], credit: credit.text })
            if (result.ok)
                told = told.concat(result.data.notes)
        }
        notes = told
        if (told.length > 0)
            Qt.callLater(open)
    }

    Column {
        x: Theme.space4
        width: parent.width - 2 * Theme.space4
        spacing: Theme.space3
        Txt {
            visible: !root.done
            width: parent.width
            muted: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
            text: "It becomes a graphic at the playhead. Its shapes, colours and texts can be changed."
        }
        Field {
            id: credit
            visible: !root.done
            width: parent.width
            name: "Author and licence, if you know them"
            placeholder: "Author and licence, if you know them"
        }
        Txt {
            visible: root.done
            width: parent.width
            text: "It is on the timeline. Not everything is as in the file:"
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Repeater {
            model: root.notes
            Txt {
                required property string modelData
                width: parent.width
                muted: true
                text: modelData
                textFormat: Text.PlainText
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
            }
        }
    }
}
