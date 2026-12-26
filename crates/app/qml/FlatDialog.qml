import QtQuick

// What was read in a flat picture, to be confirmed before it is taken apart: the picture with a frame around
// each line, and beside it the words, which can be corrected. What is not ticked stays part of the picture.
// Properties: found ({ lines: [{ text, sure, corners }], file, size }).
// Signal: confirmed(lines, shapes).
Modal {
    id: root
    property var found: ({ lines: [], file: "", size: [1, 1] })
    property var words: [] // [{ text, wanted }] for each line
    property int looked: -1
    property bool shapes: true
    signal confirmed(var lines, bool shapes)
    readonly property int count: words.filter(function (own) { return own.wanted && own.text.trim() !== "" }).length

    title: qsTr("Take the picture apart")
    acceptText: qsTr("Take apart")
    acceptEnabled: count > 0 || shapes
    onFoundChanged: {
        looked = -1
        words = found.lines.map(function (line) { return { text: line.text, wanted: line.sure >= 0.85 } })
    }
    onAccepted: {
        var lines = []
        for (var i = 0; i < words.length; i++)
            if (words[i].wanted && words[i].text.trim() !== "")
                lines.push({ text: words[i].text.trim(), corners: found.lines[i].corners })
        confirmed(lines, shapes)
    }
    function change(index, change) {
        var all = words.slice()
        all[index] = Object.assign({}, all[index], change)
        words = all
    }

    Column {
        x: Theme.space4
        width: parent.width - 2 * Theme.space4
        spacing: Theme.space3

        Txt {
            width: parent.width
            text: root.found.lines.length === 0 ? qsTr("No text was found in it. Plain shapes can still become shapes.")
                  : qsTr("Compare the words with the picture and correct them. What is not ticked stays part of the picture.")
            muted: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
        Item {
            id: sheet
            width: parent.width
            height: Math.min(width * root.found.size[1] / root.found.size[0], Theme.hitMinTouch * 6)
            readonly property real by: Math.min(width / root.found.size[0], height / root.found.size[1])
            Image {
                id: picture
                anchors.centerIn: parent
                width: root.found.size[0] * sheet.by
                height: root.found.size[1] * sheet.by
                source: root.found.file !== "" ? Format.fileUrl(root.found.file) : ""
                sourceSize.width: Math.round(width * 2)
                autoTransform: true
                asynchronous: true
                Repeater {
                    model: root.found.lines.length
                    Rectangle {
                        required property int index
                        readonly property var at: root.found.lines[index].corners
                        readonly property real dx: at[1][0] - at[0][0]
                        readonly property real dy: at[1][1] - at[0][1]
                        x: at[0][0] * sheet.by
                        y: at[0][1] * sheet.by
                        width: Math.sqrt(dx * dx + dy * dy) * sheet.by
                        height: Math.sqrt(Math.pow(at[2][0] - at[0][0], 2) + Math.pow(at[2][1] - at[0][1], 2)) * sheet.by
                        transformOrigin: Item.TopLeft
                        rotation: Math.atan2(dy, dx) * 180 / Math.PI
                        color: Theme.transparent
                        border.width: root.looked === index ? Theme.focusWidth : Theme.borderWidth
                        border.color: root.words[index] && root.words[index].wanted ? Theme.accent : Theme.muted
                    }
                }
            }
        }
        Repeater {
            model: root.words.length
            Row {
                id: row
                required property int index
                readonly property var own: root.words[index] || ({ text: "", wanted: false })
                width: parent.width
                spacing: Theme.space2
                Check {
                    id: tick
                    anchors.verticalCenter: parent.verticalCenter
                    name: qsTr("Make %1 text").arg(row.own.text)
                    follows: row.own.wanted
                    onToggled: on => root.change(row.index, { wanted: on })
                }
                Field {
                    width: parent.width - tick.width - parent.spacing
                    name: qsTr("Words of line %1").arg(row.index + 1)
                    follows: row.own.text
                    onEdited: text => root.change(row.index, { text: text, wanted: true })
                    onActiveFocusChanged: if (activeFocus) root.looked = row.index
                }
            }
        }
        Check {
            text: qsTr("Plain shapes become shapes")
            follows: root.shapes
            onToggled: on => root.shapes = on
        }
        Txt {
            width: parent.width
            text: qsTr("The nearest font that comes with reframe is used. The picture stays in the project.")
            muted: true
            small: true
            wrapMode: Text.WordWrap
            elide: Text.ElideNone
        }
    }
}
