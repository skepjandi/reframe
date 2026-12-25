import QtQuick

// Whose work a file is. Properties: assetId, fileName, credit (as published, or null). Signal:
// saved(credit).
Modal {
    id: root
    property string assetId: ""
    property string fileName: ""
    property var credit: null
    signal saved(var credit)
    title: "Source and licence"
    acceptText: "Save"
    onAboutToShow: {
        var known = credit || ({})
        titleField.text = known.title || ""
        author.text = known.author || ""
        licence.text = known.licence || ""
        source.text = known.source || ""
    }
    onAccepted: saved({ title: titleField.text, author: author.text, licence: licence.text, source: source.text })
    Column {
        x: Theme.space4
        width: parent.width - 2 * Theme.space4
        spacing: Theme.space2
        Txt {
            width: parent.width
            text: root.fileName
            textFormat: Text.PlainText
            muted: true
            elide: Text.ElideMiddle
        }
        Field { id: titleField; width: parent.width; name: "Title"; placeholder: "Title" }
        Field { id: author; width: parent.width; name: "Author"; placeholder: "Author" }
        Field { id: licence; width: parent.width; name: "Licence"; placeholder: "Licence, such as CC BY 4.0 or My own" }
        Field { id: source; width: parent.width; name: "Source"; placeholder: "Where it is from, such as an address" }
    }
}
