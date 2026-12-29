import QtQuick
import QtQuick.Controls

// The licence texts shipped with this copy, readable offline. On desktop and tablet the component
// list sits beside the text; on a phone one pane shows at a time and Back returns to the list.
// Properties: catalog (the licences JSON from the editor object), readText (a function from a
// catalogue file path to its text). Esc or the scrim closes it.
Popup {
    id: root
    property var catalog: ({ installed: false, components: [] })
    property var readText: function (file) { return "" }
    property var current: null
    property string query: ""
    property bool showText: false
    property string licenceText: ""

    readonly property bool docked: Theme.phone
    readonly property var components: catalog.components || []
    readonly property var shown: components.filter(c => query === "" || (c.name + " " + c.license).toLowerCase().indexOf(query.toLowerCase()) >= 0)

    parent: Overlay.overlay
    modal: true
    focus: true
    padding: 0
    margins: 0
    width: Overlay.overlay ? (docked ? Overlay.overlay.width : Overlay.overlay.width - 2 * Theme.space4) : 0
    height: Overlay.overlay ? (docked ? Overlay.overlay.height : Overlay.overlay.height - 2 * Theme.space4) : 0
    x: docked || !Overlay.overlay ? 0 : Theme.space4
    y: docked || !Overlay.overlay ? 0 : Theme.space4
    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside
    onOpened: list.forceActiveFocus()
    onClosed: showText = false
    onShowTextChanged: {
        if (!root.opened) return
        if (root.showText) backBtn.forceActiveFocus()
        else list.forceActiveFocus()
    }

    function select(c) {
        root.current = c
        root.licenceText = textOf(c)
        if (root.docked) root.showText = true
    }
    function isCurrent(c) {
        return !!current && current.name === c.name && current.version === c.version && current.kind === c.kind
    }
    function textOf(c) {
        var parts = []
        for (var i = 0; i < c.files.length; i++)
            parts.push("== " + c.files[i] + " ==\n\n" + root.readText(c.files[i]))
        return parts.join("\n\n")
    }

    // Esc and Back on a phone's text pane return to the list; from the list they close the dialog.
    function leaveText(event) {
        if (root.docked && root.showText) {
            root.showText = false
            event.accepted = true
        } else {
            event.accepted = false
        }
    }

    enter: Transition { NumberAnimation { property: "opacity"; from: 0; to: 1; duration: Theme.durationMed } }
    exit: null
    Overlay.modal: Scrim { }
    background: Rectangle {
        color: Theme.overlay
        radius: root.docked ? Theme.radiusSheet : Theme.radius
        border.width: Theme.borderWidth
        border.color: Theme.border
        TapHandler { gesturePolicy: TapHandler.ReleaseWithinBounds }
    }
    contentItem: FocusScope {
        focus: true
        Accessible.role: Accessible.Dialog
        Accessible.name: qsTr("Licences")
        Keys.onEscapePressed: event => root.leaveText(event)
        Keys.onBackPressed: event => root.leaveText(event)

        Item {
            id: header
            anchors.top: parent.top
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.margins: Theme.space4
            height: closeBtn.height

            Text {
                anchors.left: parent.left
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("Licences")
                color: Theme.text
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeTitle
                Accessible.role: Accessible.Heading
                Accessible.name: text
            }
            Btn {
                id: closeBtn
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("Close")
                name: qsTr("Close licences")
                icon: "x"
                variant: "ghost"
                height: root.docked ? Theme.hitMinTouch : Theme.controlHeight
                onActivated: root.close()
            }
        }

        Text {
            id: notice
            anchors.top: header.bottom
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.margins: Theme.space4
            visible: !root.catalog.installed || !!root.catalog.error
            wrapMode: Text.WordWrap
            text: root.catalog.error
                ? qsTr("The licence folder could not be read. %1").arg(Format.told(root.catalog.error))
                : qsTr("The full licence folder is not installed with this copy. Showing the reframe licence only.")
            color: Theme.muted
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeSmall
            Accessible.role: Accessible.StaticText
            Accessible.name: text
        }

        Item {
            id: body
            anchors.top: notice.visible ? notice.bottom : header.bottom
            anchors.bottom: parent.bottom
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.margins: Theme.space4

            Item {
                id: listPane
                anchors.top: parent.top
                anchors.bottom: parent.bottom
                anchors.left: parent.left
                width: root.docked ? parent.width : Math.round(parent.width * 0.36)
                visible: !root.docked || !root.showText

                Field {
                    id: search
                    anchors.top: parent.top
                    anchors.left: parent.left
                    anchors.right: parent.right
                    name: qsTr("Search licences")
                    placeholder: qsTr("Search")
                    icon: "search"
                    clearable: true
                    onEdited: t => root.query = t
                }

                ListView {
                    id: list
                    anchors.top: search.bottom
                    anchors.topMargin: Theme.space1
                    anchors.bottom: parent.bottom
                    anchors.left: parent.left
                    anchors.right: parent.right
                    // room for the focus ring around a row
                    anchors.leftMargin: -Theme.space1
                    anchors.rightMargin: -Theme.space1
                    clip: true
                    model: root.shown
                    ScrollBar.vertical: ThemedScrollBar { id: bar }
                    Accessible.role: Accessible.List
                    Accessible.name: qsTr("Licence components")
                    section.property: "kind"
                    section.criteria: ViewSection.FullString
                    section.delegate: Text {
                        leftPadding: Theme.space1
                        topPadding: Theme.space3
                        bottomPadding: Theme.space2
                        width: list.width
                        text: section
                        color: Theme.muted
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontSizeSmall
                    }
                    delegate: Item {
                        id: entry
                        required property var modelData
                        required property int index
                        width: list.width
                        height: entryRow.implicitHeight
                        ActionRow {
                            id: entryRow
                            x: Theme.space1
                            width: parent.width - 2 * Theme.space1 - bar.gutter
                            title: entry.modelData.name
                            subtitle: entry.modelData.license + (entry.modelData.version ? "  " + entry.modelData.version : "")
                            chevron: false
                            checked: root.isCurrent(entry.modelData)
                            onActivated: {
                                list.currentIndex = entry.index
                                root.select(entry.modelData)
                            }
                        }
                    }
                    Keys.onReturnPressed: event => {
                        if (currentIndex >= 0 && currentIndex < root.shown.length) root.select(root.shown[currentIndex])
                        event.accepted = true
                    }
                    Keys.onEnterPressed: event => {
                        if (currentIndex >= 0 && currentIndex < root.shown.length) root.select(root.shown[currentIndex])
                        event.accepted = true
                    }
                }
            }

            Item {
                id: textPane
                anchors.top: parent.top
                anchors.bottom: parent.bottom
                anchors.right: parent.right
                anchors.left: root.docked ? parent.left : listPane.right
                anchors.leftMargin: root.docked ? 0 : Theme.space4
                visible: !root.docked || root.showText

                Btn {
                    id: backBtn
                    anchors.top: parent.top
                    anchors.left: parent.left
                    text: qsTr("Back")
                    name: qsTr("Back to licence list")
                    icon: "arrow-left"
                    variant: "ghost"
                    visible: root.docked
                    height: Theme.hitMinTouch
                    onActivated: root.showText = false
                }

                ScrollArea {
                    id: scroll
                    anchors.top: root.docked ? backBtn.bottom : parent.top
                    anchors.bottom: parent.bottom
                    anchors.left: parent.left
                    anchors.right: parent.right
                    name: qsTr("Licence text")

                    Column {
                        width: scroll.width - (Theme.phone ? 0 : Theme.space3)
                        spacing: Theme.space3

                        Text {
                            width: parent.width
                            wrapMode: Text.WordWrap
                            visible: root.current !== null
                            text: root.current ? root.current.name + (root.current.version ? " " + root.current.version : "")
                                               + "\n" + root.current.license + (root.current.source ? "\n" + root.current.source : "") : ""
                            color: Theme.text
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontSize
                            Accessible.role: Accessible.StaticText
                            Accessible.name: text
                        }

                        TextEdit {
                            width: parent.width
                            readOnly: true
                            selectByMouse: true
                            wrapMode: TextEdit.Wrap
                            textFormat: TextEdit.PlainText
                            text: root.licenceText
                            color: Theme.text
                            font.family: Theme.monoFamily
                            font.pixelSize: Theme.fontSizeMono
                            Accessible.role: Accessible.StaticText
                            Accessible.name: qsTr("Licence text")
                        }
                    }
                }
            }
        }
    }
}
