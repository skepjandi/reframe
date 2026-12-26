import QtQuick
import QtQuick.Layouts

// The player: an aspect-fit stage over black, with the transport underneath. The host puts the
// rendered frame (an Image or a frame item) in the stage by declaring it as a child; it fills
// `stageRect`. With `stageEmpty` the stage is an intentional empty state with an import action.
// Space plays and pauses, Left/Right step a frame, Home/End jump.
//
// Properties: aspect (width / height of the project canvas), playing, position and duration
//   (ticks), fpsNum, fpsDen, showSafeAreas, fullscreen, stageEmpty,
//   hasMedia (changes what the empty stage says and offers), name.
//   Read-only: stageRect (the fitted frame inside this item, in this item's coordinates), stageBounds
//   (the frame with the black around it: handles stay inside of it).
// Signals: playToggled(bool playing), seekRequested(ticks), stepRequested(frames),
//   fullscreenToggled(bool) (the host sets `fullscreen`), safeAreasToggled(bool), loopToggled(bool),
//   cropToggled(bool), pointPicked(x, y) while `picking`, importRequested(), addRequested(),
//   pictureTapped(x, y) and pictureOpened(x, y) (a double click), as shares of the picture.
// A tap on the picture pauses while it plays and plays in full screen; otherwise it is for what is
//   under it.
// `compact` (the phone) drops the scrub bar and the transport: the host shows its own transport, the
//   timeline is the scrub surface, and the stage runs edge to edge. `keySequences` (id ->
//   sequences, the session's `shortcuts` snapshot) drives the keys; the defaults are the session's.
FocusScope {
    id: root
    // A picture is not mirrored, and neither are the buttons of a player.
    LayoutMirroring.enabled: false
    LayoutMirroring.childrenInherit: true
    property real aspect: 16 / 9
    property bool playing: false
    property real position: 0
    property real duration: 0
    property int fpsNum: 30
    property int fpsDen: 1
    property bool showSafeAreas: false
    property bool fullscreen: false
    property bool stageEmpty: true
    property bool hasMedia: false
    property string name: qsTr("Player")
    property bool compact: false
    // the keymap the keys below dispatch against; the defaults are the session's
    property var keySequences: ({ play: ["Space"], prev_frame: ["Left"], next_frame: ["Right"],
                                 start: ["Home"], end: ["End"] })
    readonly property rect stageRect: Qt.rect(stageArea.x + canvas.x, stageArea.y + canvas.y, canvas.width, canvas.height)
    // A still picture is a canvas to move around in, not something to play: `look` says how. Wheel or two
    // fingers move it, with Ctrl or a pinch it is zoomed, and Space or the middle button drag it. In
    // place of the transport is what the host gives as `canvasBar`.
    property bool still: false
    property size pictureSize: Qt.size(0, 0)
    property Component canvasBar: null
    readonly property alias look: canvasLook
    property bool grabbing: false
    signal canvasKey(string id)
    onStillChanged: grabbing = false
    onActiveFocusChanged: if (!activeFocus) grabbing = false
    Keys.onReleased: event => {
        if (event.key === Qt.Key_Space && !event.isAutoRepeat && grabbing) {
            grabbing = false
            event.accepted = true
        }
    }
    CanvasLook {
        id: canvasLook
        stage: Qt.size(stageArea.width, stageArea.height)
        picture: root.pictureSize
        density: root.Screen.devicePixelRatio
    }
    readonly property rect stageBounds: Qt.rect(stageArea.x, stageArea.y, stageArea.width, stageArea.height)
    signal playToggled(bool playing)
    signal seekRequested(real ticks)
    signal stepRequested(int frames)
    signal fullscreenToggled(bool fullscreen)
    signal safeAreasToggled(bool show)
    // the host's states behind the loop and crop buttons; `canCrop` enables the latter
    property bool looping: false
    property bool cropping: false
    property bool canCrop: false
    signal loopToggled(bool on)
    signal cropToggled(bool on)
    // while the host waits for a point of the picture: a tap reports it (0..1) instead of playing
    property bool picking: false
    // off while an open graphic takes the taps on the picture
    property bool tappable: true
    signal pictureTapped(real x, real y)
    signal pictureOpened(real x, real y)
    signal pointPicked(real x, real y)
    // while a note is placed: a tap reports a point, a drag a box (0..1), Enter the whole picture (null)
    property bool pinning: false
    property var pins: []       // the notes to show now: [{pin, number}]
    signal pinningToggled(bool on)
    signal areaPicked(var area)
    signal pinPicked(var pin)
    signal importRequested
    signal addRequested
    // How playback keeps up (the session's `load`): "smooth", "reduced" or "behind". `offerCopies` stays
    // on after a video proved too heavy, until the user answers.
    property string load: "smooth"
    property bool soundPending: false // it plays without its sound effects until they are ready
    property bool offerCopies: false
    signal copiesRequested
    signal copiesDeclined

    // The largest rectangle of this aspect inside w x h.
    function fit(w, h, ratio) {
        if (!(ratio > 0) || !(w > 0) || !(h > 0))
            return Qt.size(0, 0)
        return ratio > w / h ? Qt.size(w, w / ratio) : Qt.size(h * ratio, h)
    }

    activeFocusOnTab: true
    Accessible.role: Accessible.Pane
    Accessible.ignored: Covered.hides(root)
    Accessible.name: name
    Keys.onPressed: event => {
        var id = KeyMatch.action(root.keySequences, event.key, event.modifiers)
        if (root.still) {
            if (event.key === Qt.Key_Space) {
                grabbing = true
                event.accepted = true
            } else if (id === "zoom_in" || id === "zoom_out") {
                look.zoomBy(id === "zoom_in" ? 1.5 : 1 / 1.5)
                event.accepted = true
            } else if (id.startsWith("canvas_")) {
                canvasKey(id)
                event.accepted = true
            }
            return
        }
        if (id === "play") playToggled(!playing)
        else if (id === "prev_frame") stepRequested(-1)
        else if (id === "next_frame") stepRequested(1)
        else if (id === "start") seekRequested(0)
        else if (id === "end") seekRequested(duration)
        else return
        event.accepted = true
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: Theme.space2

        Rectangle {
            id: stageArea
            Layout.fillWidth: true
            Layout.fillHeight: true
            color: Theme.stage
            radius: root.compact ? 0 : Theme.radiusSmall
            clip: true
            Item {
                id: canvas
                readonly property size fitted: root.fit(stageArea.width, stageArea.height, root.aspect)
                width: root.still ? canvasLook.place.width : fitted.width
                height: root.still ? canvasLook.place.height : fitted.height
                x: root.still ? canvasLook.place.x : (parent.width - width) / 2
                y: root.still ? canvasLook.place.y : (parent.height - height) / 2
                clip: true

                Item {  // safe-area guides, on top of the frame
                    visible: root.showSafeAreas
                    anchors.fill: parent
                    z: 10
                    Accessible.ignored: true
                    Repeater {
                        model: [0.93, 0.9]
                        delegate: Rectangle {
                            required property real modelData
                            anchors.centerIn: parent
                            width: parent ? parent.width * modelData : 0
                            height: parent ? parent.height * modelData : 0
                            color: Theme.transparent
                            border.width: Theme.borderWidth
                            border.color: Theme.safeArea
                        }
                    }
                }
            }
            WheelHandler {
                enabled: root.still
                target: null
                onWheel: event => {
                    if (event.modifiers & (Qt.ControlModifier | Qt.MetaModifier)) {
                        canvasLook.zoomBy(Math.exp(event.angleDelta.y / 480), event.x, event.y)
                        return
                    }
                    var far = event.pixelDelta.x !== 0 || event.pixelDelta.y !== 0 ? event.pixelDelta
                                                                                   : Qt.point(event.angleDelta.x / 2, event.angleDelta.y / 2)
                    var turned = (event.modifiers & Qt.ShiftModifier) && far.x === 0
                    canvasLook.pan(turned ? far.y : far.x, turned ? 0 : far.y)
                }
            }
            PinchHandler {
                enabled: root.still
                target: null
                onScaleChanged: delta => canvasLook.zoomBy(delta, centroid.position.x, centroid.position.y)
                onTranslationChanged: delta => canvasLook.pan(delta.x, delta.y)
            }
            MouseArea {  // Space and drag, or the middle button
                enabled: root.still
                anchors.fill: parent
                z: 40
                acceptedButtons: root.grabbing ? Qt.LeftButton | Qt.MiddleButton : Qt.MiddleButton
                cursorShape: pressed ? Qt.ClosedHandCursor : root.grabbing ? Qt.OpenHandCursor : undefined
                property point last
                onPressed: mouse => last = Qt.point(mouse.x, mouse.y)
                onPositionChanged: mouse => {
                    canvasLook.pan(mouse.x - last.x, mouse.y - last.y)
                    last = Qt.point(mouse.x, mouse.y)
                }
            }
            Item {  // eyedropper: over the frame and its handles
                visible: root.picking
                z: 20
                x: canvas.x
                y: canvas.y
                width: canvas.width
                height: canvas.height
                Accessible.role: Accessible.Button
                Accessible.name: qsTr("Pick a colour from the picture")
                HoverHandler { cursorShape: Qt.CrossCursor }
                TapHandler {
                    gesturePolicy: TapHandler.WithinBounds
                    onTapped: point => root.pointPicked(point.position.x / canvas.width, point.position.y / canvas.height)
                }
            }
            Item {  // the notes, above the frame and its handles
                z: 15
                x: canvas.x
                y: canvas.y
                width: canvas.width
                height: canvas.height
                Repeater {
                    model: root.pinning ? [] : root.pins
                    PinFlag {
                        required property var modelData
                        pin: modelData.pin
                        number: modelData.number
                        picture: Qt.size(canvas.width, canvas.height)
                        onActivated: root.pinPicked(modelData.pin)
                    }
                }
            }
            FocusScope {  // placing a note
                id: placing
                visible: root.pinning
                z: 20
                x: canvas.x
                y: canvas.y
                width: canvas.width
                height: canvas.height
                activeFocusOnTab: true
                Accessible.role: Accessible.Button
                Accessible.name: qsTr("Point at what the note is about")
                Accessible.description: qsTr("Tap a point, drag a box, or press Enter for the whole picture")
                onVisibleChanged: if (visible) forceActiveFocus()
                Keys.onReturnPressed: root.areaPicked(null)
                Keys.onEnterPressed: root.areaPicked(null)
                Keys.onEscapePressed: root.pinningToggled(false)
                function share(at, size) { return Math.max(0, Math.min(1, at / size)) }
                HoverHandler { cursorShape: Qt.CrossCursor }
                TapHandler {
                    gesturePolicy: TapHandler.WithinBounds
                    onTapped: point => root.areaPicked({ x: placing.share(point.position.x, placing.width),
                                                         y: placing.share(point.position.y, placing.height), width: 0, height: 0 })
                }
                DragHandler {
                    id: boxing
                    property point from
                    property point to
                    readonly property real left: placing.share(Math.min(from.x, to.x), placing.width)
                    readonly property real top: placing.share(Math.min(from.y, to.y), placing.height)
                    readonly property real right: placing.share(Math.max(from.x, to.x), placing.width)
                    readonly property real bottom: placing.share(Math.max(from.y, to.y), placing.height)
                    target: null
                    onCentroidChanged: if (active) {
                        from = centroid.pressPosition
                        to = centroid.position
                    }
                    onActiveChanged: if (!active && right > left && bottom > top)
                        root.areaPicked({ x: left, y: top, width: right - left, height: bottom - top })
                }
                Rectangle {
                    visible: boxing.active
                    x: boxing.left * placing.width
                    y: boxing.top * placing.height
                    width: (boxing.right - boxing.left) * placing.width
                    height: (boxing.bottom - boxing.top) * placing.height
                    color: Theme.transparent
                    border.width: Theme.focusWidth
                    border.color: Theme.accent
                }
                Badge {
                    anchors.horizontalCenter: parent.horizontalCenter
                    anchors.top: parent.top
                    anchors.topMargin: Theme.space2
                    text: qsTr("Tap a point or drag a box")
                }
            }
            EmptyState {
                anchors.centerIn: parent
                visible: root.stageEmpty
                width: Math.min(parent.width - Theme.space4, 320)
                icon: "film"
                title: root.hasMedia ? qsTr("Nothing on the timeline") : qsTr("No media yet")
                hint: !root.hasMedia ? qsTr("Import a video to start editing")
                      : Theme.touch ? qsTr("Tap Media and add what you imported") : qsTr("Drag media to the timeline, or double-click it")
                Btn {
                    text: root.hasMedia ? qsTr("Add to timeline") : qsTr("Import media")
                    icon: root.hasMedia ? "plus" : "download"
                    // beside the player the Media panel has the primary one
                    variant: Theme.phone ? "primary" : "secondary"
                    onActivated: root.hasMedia ? root.addRequested() : root.importRequested()
                }
            }
            Badge {
                visible: root.load !== "smooth" || root.soundPending
                z: 21
                anchors.left: parent.left
                anchors.top: parent.top
                anchors.margins: Theme.space2
                text: root.load !== "smooth" ? qsTr("Lower quality to keep up") : qsTr("Preparing sound effects")
            }
            Rectangle {
                visible: root.offerCopies && !root.playing
                z: 21
                anchors.horizontalCenter: parent.horizontalCenter
                anchors.bottom: parent.bottom
                anchors.margins: Theme.space2
                width: Math.min(parent.width - 2 * Theme.space2, offer.implicitWidth + 2 * Theme.space3)
                height: offer.implicitHeight + 2 * Theme.space2
                radius: Theme.radiusSmall
                color: Theme.raised
                border.width: Theme.borderWidth
                border.color: Theme.outline
                TapHandler {}    // a tap beside the buttons does not play
                RowLayout {
                    id: offer
                    anchors.fill: parent
                    anchors.leftMargin: Theme.space3
                    anchors.rightMargin: Theme.space3
                    spacing: Theme.space2
                    Txt {
                        Layout.fillWidth: true
                        text: qsTr("This video is too heavy to play smoothly.")
                        wrapMode: Text.WordWrap
                        elide: Text.ElideNone
                    }
                    Btn { text: qsTr("Make small copies"); name: qsTr("Make small copies of the videos"); onActivated: root.copiesRequested() }
                    IconBtn { icon: "x"; name: qsTr("Not now"); onActivated: root.copiesDeclined() }
                }
            }
            TapHandler {
                enabled: !root.stageEmpty && !root.picking && !root.pinning && root.tappable
                function share(point) {
                    var at = canvas.mapFromItem(stageArea, point.position.x, point.position.y)
                    return Qt.point(at.x / canvas.width, at.y / canvas.height)
                }
                onSingleTapped: point => {
                    root.forceActiveFocus()
                    var at = share(point)
                    if (root.playing || root.fullscreen)
                        root.playToggled(!root.playing)
                    else
                        root.pictureTapped(at.x, at.y)
                }
                onDoubleTapped: point => {
                    var at = share(point)
                    if (!root.playing && !root.fullscreen)
                        root.pictureOpened(at.x, at.y)
                }
            }
        }

        Loader {
            visible: root.still && !root.fullscreen
            active: visible
            Layout.fillWidth: true
            sourceComponent: root.canvasBar
        }

        Scrubber {
            visible: !root.compact && !root.still
            Layout.fillWidth: true
            value: root.position
            duration: root.duration
            fpsNum: root.fpsNum
            fpsDen: root.fpsDen
            name: qsTr("%1 seek").arg(root.name)
            keySequences: root.keySequences
            onSeekRequested: ticks => root.seekRequested(ticks)
        }

        // The buttons to play stand in the middle and stay where they are, whatever is selected. In a
        // narrow player what the keyboard and the scrub bar do too is left out, then the buttons for
        // the view go below.
        Item {
            id: transport
            visible: !root.compact && !root.still
            Layout.fillWidth: true
            implicitHeight: stacked ? playButtons.implicitHeight + Theme.space1 + viewButtons.implicitHeight
                                    : Math.max(playButtons.implicitHeight, viewButtons.implicitHeight)
            readonly property real stepWidth: stepBack.implicitWidth + Theme.space1
            readonly property real least: now.implicitWidth + play.implicitWidth + 2 * stepWidth + Theme.space2
            readonly property real beside: stacked ? 0 : viewButtons.implicitWidth + Theme.space2
            readonly property bool stacked: root.width < least + viewButtons.implicitWidth + Theme.space2
            readonly property bool skips: !Theme.phone && root.width >= least + 2 * stepWidth + beside
            readonly property bool active: root.duration > 0
            Row {
                anchors.left: parent.left
                height: playButtons.height
                spacing: Theme.space1
                Timecode {
                    id: now
                    anchors.verticalCenter: parent.verticalCenter
                    ticks: root.position
                    fpsNum: root.fpsNum
                    fpsDen: root.fpsDen
                    large: true
                }
                Txt {
                    visible: !Theme.phone && now.implicitWidth + implicitWidth + Theme.space3 <= playButtons.x
                    anchors.verticalCenter: parent.verticalCenter
                    text: "/ " + Format.timecode(root.duration, root.fpsNum, root.fpsDen)
                    mono: true
                    muted: true
                    elide: Text.ElideNone
                    Accessible.ignored: true
                }
            }
            Row {
                id: playButtons
                spacing: Theme.space1
                x: Math.round(Math.max(now.implicitWidth + Theme.space2,
                                       Math.min((parent.width - width) / 2, parent.width - transport.beside - width)))
                IconBtn {
                    icon: "skip-back"
                    name: qsTr("Go to start")
                    anchors.verticalCenter: parent.verticalCenter
                    visible: transport.skips
                    enabled: transport.active
                    onActivated: root.seekRequested(0)
                }
                IconBtn {
                    id: stepBack
                    icon: "step-back"
                    name: qsTr("Previous frame")
                    anchors.verticalCenter: parent.verticalCenter
                    enabled: transport.active
                    onActivated: root.stepRequested(-1)
                }
                Btn {
                    id: play
                    icon: root.playing ? "pause" : "play"
                    text: ""
                    variant: "primary"
                    name: root.playing ? qsTr("Pause") : qsTr("Play")
                    tip: name
                    enabled: transport.active
                    implicitWidth: Theme.touch ? Theme.hitMinTouch : Theme.controlProminent
                    implicitHeight: implicitWidth
                    onActivated: root.playToggled(!root.playing)
                }
                IconBtn {
                    icon: "step-forward"
                    name: qsTr("Next frame")
                    anchors.verticalCenter: parent.verticalCenter
                    enabled: transport.active
                    onActivated: root.stepRequested(1)
                }
                IconBtn {
                    icon: "skip-forward"
                    name: qsTr("Go to end")
                    anchors.verticalCenter: parent.verticalCenter
                    visible: transport.skips
                    enabled: transport.active
                    onActivated: root.seekRequested(root.duration)
                }
            }
            Row {
                id: viewButtons
                anchors.right: parent.right
                y: transport.stacked ? playButtons.height + Theme.space1 : (playButtons.height - height) / 2
                spacing: Theme.space1
                IconBtn {
                    icon: "repeat"
                    name: qsTr("Loop playback")
                    visible: !Theme.phone
                    checkable: true
                    follows: root.looping
                    onToggled: v => root.loopToggled(v)
                }
                IconBtn {
                    icon: "crop"
                    name: qsTr("Crop the clip")
                    visible: !Theme.phone
                    enabled: root.canCrop
                    checkable: true
                    follows: root.cropping
                    onToggled: v => root.cropToggled(v)
                }
                IconBtn {
                    icon: "pencil"
                    name: qsTr("Add a note on the picture")
                    visible: !Theme.phone
                    enabled: !root.stageEmpty
                    checkable: true
                    follows: root.pinning
                    onToggled: on => root.pinningToggled(on)
                }
                IconBtn {
                    icon: "frame"
                    name: qsTr("Safe areas")
                    visible: !Theme.phone
                    checkable: true
                    follows: root.showSafeAreas
                    onToggled: v => { root.showSafeAreas = v; root.safeAreasToggled(v) }
                }
                IconBtn {
                    icon: root.fullscreen ? "minimize" : "maximize"
                    name: root.fullscreen ? qsTr("Exit full screen") : qsTr("Full screen")
                    visible: !Theme.phone || root.fullscreen
                    onActivated: root.fullscreenToggled(!root.fullscreen)
                }
            }
        }
    }
}
