import QtQuick
import QtQuick.Window

// The picture of an HDR project with its real highlights, in a window of its own: the rest of the app is drawn
//   for normal screens. Left of the split it is HDR, right of it what a normal screen shows; drag to move it.
// Properties: generation (of the preview, see main.qml), aspect (width / height of the canvas).
//   Read-only: showsHdr (set by cpp/hdr_window.cpp: the screen really shows HDR).
// On an iPhone or iPad it fills the screen and has a button to go back.
// Signals: screenMoved() (Qt decides about HDR once per window, so the host makes a new one), dismissed().
Window {
    id: root
    // Qt reads this name when it makes the window's picture (QSGRhiSupport).
    property string _qt_sg_hdr_format: "scrgb"
    property bool showsHdr: false
    property string generation: ""
    property real aspect: 16 / 9
    property real split: 1
    readonly property bool _apple: Qt.platform.os === "osx" || Qt.platform.os === "ios"
    readonly property bool _phone: Qt.platform.os === "ios"
    visibility: _phone ? Window.FullScreen : Window.Windowed
    signal screenMoved
    signal dismissed
    title: showsHdr ? qsTr("HDR picture") : qsTr("HDR picture (this screen shows normal colours)")
    width: Theme.dialogWidth * 1.5
    height: width / aspect
    color: Theme.stage
    onScreenChanged: if (visible) screenMoved()
    onClosing: dismissed()

    Image {
        id: signalPicture
        visible: false
        source: root.generation === "" ? "" : "image://frames/hdr/" + root.generation
        cache: false
        smooth: false
    }
    Image {
        id: normalPicture
        visible: false
        source: root.generation === "" ? "" : "image://frames/" + root.generation
        cache: false
    }
    ShaderEffect {
        anchors.centerIn: parent
        width: Math.min(parent.width, parent.height * root.aspect)
        height: width / root.aspect
        readonly property var bytes: signalPicture
        readonly property var normal: normalPicture
        readonly property real hdr: root.showsHdr && signalPicture.status === Image.Ready ? 1 : 0
        // Windows counts in steps of 80 nits; on Apple devices 1.0 is the white of everything else on screen.
        readonly property real white: root._apple ? 1 : 203 / 80
        readonly property real split: root.split
        readonly property size size: Qt.size(signalPicture.implicitWidth / 2, signalPicture.implicitHeight)
        fragmentShader: "qrc:/qt/qml/org/reframe/app/shaders/hdr_view.frag.qsb"
        MouseArea {
            anchors.fill: parent
            onPositionChanged: mouse => root.split = Math.max(0, Math.min(1, mouse.x / width))
            onDoubleClicked: root.split = root.split > 0 ? 0 : 1
        }
    }
    IconBtn {
        visible: root._phone
        icon: "x"
        name: qsTr("Close")
        x: Theme.space3
        y: Theme.space3 + parent.SafeArea.margins.top
        onActivated: root.close()
    }
    Shortcut { sequences: [StandardKey.Close, "Esc"]; onActivated: root.close() }
}
