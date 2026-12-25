import QtQuick
import org.reframe.app

// Which language the interface is shown in. A change is seen at once; projects do not change.
// Properties: language (a code, or "" to follow the system). Signals: languagePicked(code).
Modal {
    id: root
    property string language: ""
    signal languagePicked(string code)
    readonly property var _codes: [""].concat(Array.from(Language.known()))
    title: qsTr("Language")
    acceptText: qsTr("Close")
    rejectText: ""

    Column {
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.margins: Theme.space4
        spacing: Theme.space3
        Dropdown {
            width: parent.width
            name: qsTr("Language")
            // each language in its own words, so that everybody finds theirs
            model: root._codes.map(function (code) {
                return { value: code, label: code === "" ? qsTr("Same as the system") : Qt.locale(code).nativeLanguageName }
            })
            selection: Math.max(0, root._codes.indexOf(root.language))
            onPicked: (index, value) => root.languagePicked(value)
        }
        Txt {
            width: parent.width
            text: qsTr("Your language is missing? The guide on our wiki says how to add it.")
            small: true
            muted: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
    }
}
