import QtQuick

// The words of a still in other languages. Properties: still (the published one), edit (an action of
// the editor).
Modal {
    id: root
    property var still: null
    property var edit: function (action, args) { return ({ ok: false }) }
    property string language: ""
    readonly property var texts: still ? still.texts : []
    readonly property var known: still ? still.languages : []
    readonly property var own: {
        for (var i = 0; i < known.length; i++)
            if (known[i].language === language)
                return known[i].words
        return []
    }
    property string problem: ""

    title: "Words in other languages"
    acceptText: "Done"
    rejectText: ""

    function said(node) {
        for (var i = 0; i < own.length; i++)
            if (own[i].node === node)
                return own[i].text
        return ""
    }
    function say(node, text) {
        var words = own.filter(function (word) { return word.node !== node })
        if (text !== "")
            words = words.concat([{ node: node, text: text }])
        var result = edit("translate_still", { still: still.id, language: language, words: words })
        problem = result.ok ? "" : result.error
    }

    Column {
        x: Theme.space4
        width: parent.width - 2 * Theme.space4
        spacing: Theme.space3
        Txt {
            width: parent.width
            text: root.texts.length === 0 ? "This picture has no words."
                  : "Each language becomes a file of its own. A word that gets too long for its place is told when you export."
            muted: true
            small: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Flow {
            width: parent.width
            spacing: Theme.space1
            Repeater {
                model: root.known
                Chip {
                    required property var modelData
                    text: modelData.language
                    selected: root.language === modelData.language
                    onActivated: root.language = modelData.language
                }
            }
        }
        Field {
            width: parent.width
            name: "Language"
            placeholder: "de, fr, pt-BR"
            follows: root.language
            onCommitted: text => { root.language = text.trim(); root.problem = "" }
        }
        Txt {
            visible: root.problem !== ""
            width: parent.width
            text: root.problem
            color: Theme.danger
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Repeater {
            model: root.language === "" ? [] : root.texts
            Column {
                id: line
                required property var modelData
                width: parent.width
                spacing: Theme.space1
                Txt { width: parent.width; text: line.modelData.text; muted: true; small: true }
                Field {
                    width: parent.width
                    name: line.modelData.text + " in " + root.language
                    follows: root.said(line.modelData.node)
                    onCommitted: text => root.say(line.modelData.node, text)
                }
            }
        }
    }
}
