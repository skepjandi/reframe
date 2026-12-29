import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// Charts: a table of numbers becomes a chart, and the selected chart can be changed here.
// Properties: chart ({data, set} of the selected chart, or null). Signals: addRequested(data, set),
//   changeRequested(data, set).
ScrollArea {
    id: root
    name: qsTr("Charts")
    property var chart: null
    readonly property var kinds: [{ value: "bar", label: qsTr("Bars") }, { value: "line", label: qsTr("Line") },
                                  { value: "area", label: qsTr("Area") }, { value: "donut", label: qsTr("Donut") },
                                  { value: "progress", label: qsTr("Progress") }, { value: "number", label: qsTr("Big number") },
                                  { value: "table", label: qsTr("Table") }, { value: "scatter", label: qsTr("Points") },
                                  { value: "race", label: qsTr("Race") }]
    readonly property string sample: qsTr("Month,Visitors\nJan,1200\nFeb,1850\nMar,2400\nApr,3100")
    property string kind: "bar"
    property bool values: false
    property bool stacked: false
    property bool horizontal: false
    signal addRequested(string data, var set)
    signal changeRequested(string data, var set)

    onChartChanged: _follow()
    Component.onCompleted: _follow()
    function _follow() {
        if (chart === null)
            return
        kind = chart.set.kind
        values = chart.set.values === true
        stacked = chart.set.stacked === true
        horizontal = chart.set.horizontal === true
        titleField.text = chart.set.title || ""
        sourceField.text = chart.set.source || ""
        if (!table.activeFocus)
            table.text = _named(chart.data)
    }
    // A chart does not keep what its column of labels is called; what was typed there stays for its table.
    function _named(data) {
        var typed = /^([^,;\t\n"]+)[,;\t](.*)/.exec(table.text), header = data.split("\n")[0]
        var blank = "Label" // not text
        if (typed === null || header !== blank + "," + typed[2].replace(/[;\t]/g, ","))
            return data
        return typed[1] + data.slice(blank.length)
    }
    function _set() {
        return { kind: kind, title: titleField.text, source: sourceField.text,
                 values: values, stacked: stacked, horizontal: horizontal }
    }
    function _change() {
        if (chart !== null)
            changeRequested(table.text, _set())
    }
    function _kindIndex() {
        for (var i = 0; i < kinds.length; i++)
            if (kinds[i].value === kind)
                return i
        return 0
    }

    ColumnLayout {
        width: root.width - (Theme.phone ? 0 : Theme.space3)
        spacing: Theme.space2
        RowLayout {
            Layout.fillWidth: true
            Txt { text: qsTr("Kind"); muted: true; Layout.fillWidth: true }
            Dropdown {
                name: qsTr("Kind of chart")
                model: root.kinds
                selection: root._kindIndex()
                onPicked: (index, value) => { root.kind = value; root._change() }
            }
        }
        Txt {
            Layout.fillWidth: true
            wrapMode: Text.WordWrap
            muted: true
            small: true
            text: qsTr("Type the numbers, or paste cells from a spreadsheet or a CSV file. Names in the first row, labels in the first column.")
        }
        TextArea {
            id: table
            Layout.fillWidth: true
            Layout.preferredHeight: Theme.rowTall * 4
            Accessible.name: qsTr("Numbers of the chart")
            text: root.sample
            wrapMode: TextArea.NoWrap
            color: Theme.text
            selectionColor: Theme.accent
            selectedTextColor: Theme.textOnAccent
            font.family: Theme.monoFamily
            font.pixelSize: Theme.fontSize
            background: Rectangle {
                color: Theme.field
                radius: Theme.radiusSmall
                border.width: table.activeFocus ? Theme.focusWidth : Theme.borderWidth
                border.color: table.activeFocus ? Theme.accent : Theme.outline
            }
            Keys.onEscapePressed: focus = false
        }
        Field {
            id: titleField
            Layout.fillWidth: true
            name: qsTr("Title of the chart")
            placeholder: qsTr("Title")
            onAccepted: root._change()
        }
        Field {
            id: sourceField
            Layout.fillWidth: true
            name: qsTr("Source of the numbers")
            placeholder: qsTr("Source of the numbers")
            onAccepted: root._change()
        }
        Repeater {
            model: [{ key: "values", label: qsTr("Write the numbers"), kinds: ["bar", "line", "area", "donut"] },
                    { key: "stacked", label: qsTr("On top of each other"), kinds: ["bar", "area"] },
                    { key: "horizontal", label: qsTr("From left to right"), kinds: ["bar"] }]
            delegate: RowLayout {
                id: row
                required property var modelData
                visible: modelData.kinds.indexOf(root.kind) >= 0
                Layout.fillWidth: true
                Txt { text: row.modelData.label; muted: true; Layout.fillWidth: true }
                Toggle {
                    name: row.modelData.label
                    follows: root[row.modelData.key]
                    onToggled: on => { root[row.modelData.key] = on; root._change() }
                }
            }
        }
        Flow {
            Layout.fillWidth: true
            spacing: Theme.space2
            Btn {
                visible: root.chart !== null
                text: qsTr("Update the chart")
                variant: "primary"
                onActivated: root._change()
            }
            Btn {
                text: qsTr("Add a chart")
                icon: "plus"
                variant: root.chart === null ? "primary" : "secondary"
                onActivated: root.addRequested(table.text, root._set())
            }
        }
    }
}
