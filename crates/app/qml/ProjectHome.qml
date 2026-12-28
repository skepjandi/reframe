import QtQuick
import QtQuick.Controls

// The phone's start page: the brand, one New project action and the recent projects as cards.
// Everything on this page is local; there is no account or sign-in. It grows by the safe areas.
// Properties: recent ([{path, name, folder, exists, modified, poster, kind}]), resumeName (the project
// still open in the editor, "" for none) and resumeUnsaved. Signals: resumeRequested(), newRequested(),
// openRequested(), recentOpened(path), recentForgotten(path), deleteRequested(path, name). With
// `library` the projects are the ones in the app's own storage: they can be deleted, and no folder opened.
Item {
    id: root
    property var recent: []
    readonly property var icons: ({ photo: "image", design: "square-pen" })
    property string resumeName: ""
    property bool resumeUnsaved: false
    property bool canAsk: false // an AI provider is set up
    signal makeRequested(string text)
    signal resumeRequested
    signal newRequested
    signal openRequested
    property bool library: false
    signal recentOpened(string path)
    signal recentForgotten(string path)
    signal deleteRequested(string path, string name)

    readonly property real _gutter: Theme.space4
    readonly property real _cardWidth: Math.floor((width - 2 * _gutter - Theme.gap) / 2)
    Accessible.role: Accessible.Pane
    Accessible.name: qsTr("Projects")

    Rectangle {
        anchors.fill: parent
        color: Theme.ground
    }
    Flickable {
        id: scroller
        anchors.fill: parent
        anchors.topMargin: root.SafeArea.margins.top
        contentWidth: width
        contentHeight: column.height + root.SafeArea.margins.bottom + Theme.space5
        clip: true
        ScrollBar.vertical: ThemedScrollBar {}
        Column {
            id: column
            x: root._gutter
            width: parent.width - 2 * root._gutter
            spacing: Theme.space4

            Item {
                width: parent.width
                height: Theme.controlHeight + Theme.space4
                Row {
                    anchors.left: parent.left
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: Theme.space2
                    BrandMark { size: Theme.iconSizeLarge + Theme.space1; anchors.verticalCenter: parent.verticalCenter }
                    Txt {
                        text: "reframe"
                        font.pixelSize: Theme.fontSizeLarge
                        font.weight: Font.DemiBold
                        anchors.verticalCenter: parent.verticalCenter
                        Accessible.ignored: true
                    }
                }
                IconBtn {
                    visible: !root.library
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    icon: "folder-open"
                    name: qsTr("Open a project folder")
                    onActivated: root.openRequested()
                }
            }

            ActionRow {
                visible: root.resumeName !== ""
                width: parent.width
                icon: "pencil"
                title: qsTr("Continue editing")
                subtitle: root.resumeName + (root.resumeUnsaved ? qsTr(" \u00B7 unsaved changes") : "")
                name: qsTr("Continue editing %1").arg(root.resumeName)
                onActivated: root.resumeRequested()
            }
            Field {
                id: wish
                visible: root.canAsk
                width: parent.width
                name: qsTr("What do you want to make?")
                placeholder: qsTr("What do you want to make?")
                icon: "bot"
                onAccepted: {
                    if (text.trim() === "")
                        return
                    root.makeRequested(text.trim())
                    text = ""
                }
            }
            Btn {
                width: parent.width
                implicitHeight: Theme.rowTall
                text: qsTr("New project")
                icon: "plus"
                variant: "primary"
                onActivated: root.newRequested()
            }
            Txt {
                width: parent.width
                text: qsTr("Edits stay on this device. No account, no watermark.")
                muted: true
                small: true
                wrapMode: Text.WordWrap
                elide: Text.ElideNone
            }

            Txt {
                visible: root.recent.length > 0
                text: qsTr("Recent projects")
                font.weight: Font.DemiBold
                font.pixelSize: Theme.fontSizeTitle
                Accessible.role: Accessible.Heading
            }
            Flow {
                width: parent.width
                spacing: Theme.gap
                visible: root.recent.length > 0
                Repeater {
                    model: root.recent
                    delegate: Interactive {
                        id: card
                        required property var modelData
                        readonly property bool present: modelData.exists !== false
                        readonly property string dateText: modelData.modified > 0
                            ? new Date(modelData.modified).toLocaleString(Qt.locale(), Locale.ShortFormat) : ""
                        width: root._cardWidth
                        height: root._cardWidth * 0.62 + Theme.rowTall
                        excluded: more
                        name: modelData.name + (present ? "" : qsTr(" (folder missing)"))
                        Accessible.role: Accessible.Button
                        onActivated: if (present) root.recentOpened(modelData.path)
                        Rectangle {
                            anchors.fill: parent
                            radius: Theme.radiusSheet
                            color: Theme.raised
                            border.width: Theme.borderWidth
                            border.color: Theme.border
                        }
                        Rectangle {
                            id: thumb
                            x: Theme.space1
                            y: Theme.space1
                            width: parent.width - 2 * Theme.space1
                            height: parent.height - Theme.rowTall - Theme.space1
                            radius: Theme.radiusSheet - Theme.space1
                            color: Theme.field
                            clip: true
                            Image {
                                id: posterImage
                                anchors.fill: parent
                                source: Format.fileUrl(card.modelData.poster)
                                cache: false // the same file has a new picture after a save
                                fillMode: Image.PreserveAspectCrop
                                asynchronous: true
                            }
                            Icon {
                                anchors.centerIn: parent
                                name: card.present ? (root.icons[card.modelData.kind] || "clapperboard") : "circle-exclamation-point"
                                size: Theme.iconSizeLarge
                                color: card.present ? Theme.muted : Theme.danger
                                visible: posterImage.status !== Image.Ready
                            }
                        }
                        Column {
                            anchors.left: parent.left
                            anchors.right: more.left
                            anchors.leftMargin: Theme.space3
                            anchors.top: thumb.bottom
                            anchors.topMargin: Theme.space2
                            Txt {
                                width: parent.width
                                text: card.modelData.name
                                font.weight: Font.Medium
                            }
                            Txt {
                                width: parent.width
                                text: !card.present ? qsTr("Folder missing")
                                    : card.modelData.kind === "photo" ? qsTr("Photo · %1").arg(card.dateText)
                                    : card.modelData.kind === "design" ? qsTr("Design · %1").arg(card.dateText) : card.dateText
                                small: true
                                color: card.present ? Theme.muted : Theme.danger
                            }
                        }
                        Rectangle {
                            anchors.fill: parent
                            radius: Theme.radiusSheet
                            color: card.stateLayer
                        }
                        IconBtn {
                            id: more
                            anchors.right: parent.right
                            anchors.bottom: parent.bottom
                            icon: "ellipsis"
                            name: qsTr("Actions for %1").arg(card.modelData.name)
                            onActivated: {
                                cardMenu.project = card.modelData
                                cardMenu.openAt(more)
                            }
                        }
                    }
                }
            }
            EmptyState {
                visible: root.recent.length === 0
                width: parent.width
                height: implicitHeight + Theme.space6
                icon: "clapperboard"
                title: qsTr("No projects yet")
                hint: qsTr("Create one to start cutting. Your projects are listed here.")
            }
        }
    }
    PopupMenu {
        id: cardMenu
        property var project: ({})
        name: project.name || qsTr("Project")
        model: root.library ? [{ label: qsTr("Delete project"), icon: "trash", danger: true }]
                            : [{ label: qsTr("Remove from this list"), icon: "x" }]
        onTriggered: root.library ? root.deleteRequested(project.path, project.name) : root.recentForgotten(project.path)
    }
}
