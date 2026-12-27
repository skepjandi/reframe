import QtQuick

// Before an SVG, Lottie or HTML file comes in: where it is from. Afterwards: what is not as in the
// file. Properties: files (paths), run (an action). Everything goes on the timeline at the playhead.
Modal {
    id: root
    property var files: []
    property var notes: []
    property var run: function (action, args) { return ({ ok: false }) }
    readonly property bool done: notes.length > 0
    function isPage(file) { return /\.(html?|zip)$/i.test(file) }

    title: files.length === 1 ? qsTr("Import %1").arg(String(files[0]).replace(/^.*[\\/]/, "")) : qsTr("Import %1 files").arg(files.length)
    acceptText: done ? qsTr("Done") : qsTr("Import")
    rejectText: done ? "" : qsTr("Cancel")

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
            var result = run(isPage(files[i]) ? "import_page" : "import_vector", { path: files[i], credit: credit.text })
            if (result.ok)
                told = told.concat(result.data.notes.map(Format.told))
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
            text: root.files.some(root.isPage) ? qsTr("It becomes a scene at the playhead, with the pictures beside it. Programs in it do not run, and nothing is loaded from the internet.")
                    : qsTr("It becomes a graphic at the playhead. Its shapes, colours and texts can be changed.")
        }
        Field {
            id: credit
            visible: !root.done
            width: parent.width
            name: qsTr("Author and licence, if you know them")
            placeholder: qsTr("Author and licence, if you know them")
        }
        Txt {
            visible: root.done
            width: parent.width
            text: qsTr("It is on the timeline. Not everything is as in the file:")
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
