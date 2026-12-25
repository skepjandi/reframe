import QtQuick

// Whose work a file is. Properties: assetId, fileName, credit (as published, or null). Signal:
// saved(credit).
Modal {
    id: root
    property string assetId: ""
    property string fileName: ""
    property var credit: null
    signal saved(var credit)
    title: qsTr("Source and licence")
    acceptText: qsTr("Save")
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
        Field { id: titleField; width: parent.width; name: qsTr("Title"); placeholder: qsTr("Title") }
        Field { id: author; width: parent.width; name: qsTr("Author"); placeholder: qsTr("Author") }
        Field { id: licence; width: parent.width; name: qsTr("Licence"); placeholder: qsTr("Licence, such as CC BY 4.0 or My own") }
        Field { id: source; width: parent.width; name: qsTr("Source"); placeholder: qsTr("Where it is from, such as an address") }
    }
}
