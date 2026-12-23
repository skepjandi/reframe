import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import org.reframe.app

// Every component in every state, for design review and as a living spec (`reframe-app --gallery`).
// The class switch drives the same LayoutClass the editor uses, so each component can be seen in the
// desktop, tablet and phone (touch) sizing. The timeline and player examples are live.
FocusScope {
    id: root
    readonly property int sectionCount: {
        var n = 0
        for (var i = 0; i < column.children.length; i++)
            if (column.children[i].objectName === "section")
                n++
        return n
    }
    property var tracks: TimelineMath.fixture(12, 4)
    property real playhead: 0
    property bool playing: false
    property string forced: "auto"

    // "auto" follows the window; the others pin the class (touch for phone).
    Binding {
        target: LayoutClass
        property: "windowWidth"
        value: root.forced === "desktop" ? 1280 : (root.forced === "tablet" ? 900 : (root.forced === "phone" ? 420 : root.width))
        when: root.forced !== "auto"
    }
    Binding {
        target: LayoutClass
        property: "touchPrimary"
        value: root.forced === "phone"
        when: root.forced !== "auto"
    }

    Rectangle { anchors.fill: parent; color: Theme.ground }

    Item {
        id: bar
        width: parent.width
        height: Theme.controlHeight + Theme.space4
        Rectangle { anchors.fill: parent; color: Theme.panel }
        Txt {
            x: Theme.space4
            anchors.verticalCenter: parent.verticalCenter
            text: "reframe components"
            font.pixelSize: Theme.fontSizeTitle
            font.weight: Font.DemiBold
            Accessible.role: Accessible.Heading
        }
        Segmented {
            anchors.right: parent.right
            anchors.rightMargin: Theme.space4
            anchors.verticalCenter: parent.verticalCenter
            name: "Layout class"
            model: [{ value: "auto", label: "Auto" }, { value: "desktop", label: "Desktop" },
                    { value: "tablet", label: "Tablet" }, { value: "phone", label: "Phone" }]
            current: 0
            onPicked: (i, v) => root.forced = v
        }
        Toggle {
            anchors.right: parent.right
            anchors.rightMargin: 360
            anchors.verticalCenter: parent.verticalCenter
            text: "Reduced motion"
            checked: Theme.forceReducedMotion
            onToggled: c => Theme.forceReducedMotion = c
        }
    }

    ScrollArea {
        anchors.top: bar.bottom
        anchors.bottom: parent.bottom
        width: parent.width
        name: "Component gallery"
        Column {
            id: column
            x: Theme.space4
            width: root.width - 2 * Theme.space4
            spacing: Theme.space2

            GallerySection {
                title: "Color and type"
                note: "Graphite ground, one signal-lime accent, clip colours by type. Instrument Sans for the UI, JetBrains Mono for numbers."
                Repeater {
                    model: [["ground", Theme.ground], ["panel", Theme.panel], ["raised", Theme.raised], ["field", Theme.field],
                            ["border", Theme.border], ["text", Theme.text], ["muted", Theme.muted], ["accent", Theme.accent],
                            ["playhead", Theme.playhead], ["danger", Theme.danger], ["success", Theme.success],
                            ["clipVideo", Theme.clipVideo], ["clipOverlay", Theme.clipOverlay], ["clipAudio", Theme.clipAudio]]
                    delegate: Column {
                        required property var modelData
                        spacing: Theme.space1
                        Rectangle {
                            width: 88; height: 48; radius: Theme.radiusSmall; color: modelData[1]
                            border.width: Theme.borderWidth; border.color: Theme.border
                            Accessible.ignored: true
                        }
                        Txt { text: modelData[0]; small: true; muted: true; Accessible.ignored: true }
                        Txt { text: Format.hex(modelData[1]); small: true; mono: true; Accessible.ignored: true }
                    }
                }
                Column {
                    spacing: Theme.space1
                    Txt { text: "Instrument Sans: the timeline is the hero"; font.pixelSize: Theme.fontSizeLarge }
                    Txt { text: "Instrument Sans Medium and SemiBold for emphasis"; font.weight: Font.DemiBold }
                    Txt { text: "00:01:23:07  JetBrains Mono, fixed-width digits"; mono: true }
                    Txt { text: "Small label 11 px"; small: true; muted: true }
                }
            }

            GallerySection {
                title: "Brand mark"
                note: "Drawn from theme tokens; the small-size cut applies at 32 px and below."
                BrandMark { size: 128 }
                BrandMark { size: 64 }
                BrandMark { size: 32 }
                BrandMark { size: 24 }
                BrandMark { size: 16 }
            }

            GallerySection {
                title: "Icons"
                note: Icons.names.length + " vendored Lucide icons (ISC), tinted from theme tokens."
                Repeater {
                    model: Icons.names
                    delegate: Column {
                        required property string modelData
                        width: 72
                        spacing: 2
                        Icon { name: modelData; anchors.horizontalCenter: parent.horizontalCenter }
                        Txt { text: modelData; small: true; muted: true; width: parent.width; horizontalAlignment: Text.AlignHCenter; Accessible.ignored: true }
                    }
                }
            }

            GallerySection {
                title: "Buttons and chips"
                Btn { text: "Primary"; variant: "primary"; icon: "upload" }
                Btn { text: "Secondary" }
                Btn { text: "Ghost"; variant: "ghost" }
                Btn { text: "Destructive"; variant: "destructive"; icon: "trash" }
                Btn { text: "Disabled"; enabled: false }
                IconBtn { icon: "play"; name: "Play" }
                IconBtn { icon: "magnet"; name: "Snapping"; checkable: true; checked: true }
                IconBtn { icon: "lock"; name: "Locked"; enabled: false }
                Chip { text: "Video" }
                Chip { text: "Selected"; selected: true }
                Chip { text: "Removable"; removable: true; icon: "film" }
                Badge { text: "New"; tone: "accent" }
                Badge { text: "Error"; tone: "danger" }
                Badge { tone: "success" }
            }

            GallerySection {
                title: "Selection controls"
                Toggle { text: "Auto save"; checked: true }
                Toggle { text: "Off" }
                Check { text: "Include audio"; checked: true }
                Check { text: "Mixed"; partial: true }
                Check { text: "Unchecked" }
                RadioGroup { name: "Aspect"; model: ["9:16", "16:9", "1:1"]; current: 0 }
                Segmented { name: "Frame rate"; model: [{ value: 24, label: "24" }, { value: 30, label: "30" }, { value: 60, label: "60" }]; current: 1 }
                TabStrip { name: "Panel tabs"; model: [{ label: "Media" }, { label: "Effects" }, { label: "Audio", badge: "2" }]; width: 320 }
                Dropdown { name: "Codec"; model: ["H.264", "HEVC", "VP9"]; current: 0 }
            }

            GallerySection {
                title: "Inputs"
                Field { name: "Search media"; placeholder: "Search media"; icon: "search"; clearable: true; width: 240 }
                Field { name: "Name"; text: "Invalid name"; invalid: true; width: 240 }
                NumberField { name: "Position X"; value: 540; from: 0; to: 1080; width: 96; suffix: " px" }
                NumberField { name: "Scale"; value: 1; from: 0.1; to: 4; step: 0.05; decimals: 2; width: 96 }
                ParamSlider { label: "Opacity"; value: 80; defaultValue: 100; suffix: "%"; width: 320 }
                ParamSlider { label: "Position"; from: -100; to: 100; value: 20; keyframeable: true; keyframeState: "on"; width: 320 }
                Row {
                    spacing: Theme.space2
                    KeyframeDiamond { keyframeState: "off" }
                    KeyframeDiamond { keyframeState: "on" }
                    KeyframeDiamond { keyframeState: "between" }
                }
                Row {
                    spacing: Theme.space2
                    ColorSwatch { value: Theme.accent }
                    ColorSwatch { value: Theme.danger; selected: true }
                    ColorSwatch { value: Qt.rgba(1, 1, 1, 0.5) }
                }
                ColorPicker { width: 280; height: 320; alphaEnabled: true
                              swatches: [Format.hex(Theme.text), Format.hex(Theme.ground), Format.hex(Theme.accent), Format.hex(Theme.danger), Format.hex(Theme.raised)] }
            }

            GallerySection {
                title: "Curves and color"
                CurveEditor { width: 240; height: 240; mode: "bezier"; name: "Easing curve" }
                CurveEditor { width: 240; height: 240; mode: "nodes"; values: [0.2, 0.6, 1, 0.5]; minY: 0; maxY: 2; name: "Speed curve" }
                CurvesPanel { width: 260; height: 320 }
                ColorWheel { width: 200; height: 240; label: "Shadows" }
                ColorWheel { width: 200; height: 240; label: "Highlights"; hue: 0.1; sat: 0.5 }
            }

            GallerySection {
                title: "Panels and navigation"
                ToolRail { height: 260; current: "media"
                           model: [{ id: "media", icon: "folder", label: "Media" }, { id: "text", icon: "type", label: "Text" },
                                   { id: "fx", icon: "sparkles", label: "Effects" }, { id: "adj", icon: "sliders-horizontal", label: "Adjust" }] }
                ToolRail { width: 320; horizontal: true; current: "media"; name: "Bottom tools"
                           model: [{ id: "media", icon: "folder", label: "Media" }, { id: "text", icon: "type", label: "Text" },
                                   { id: "fx", icon: "sparkles", label: "Effects" }] }
                Panel { title: "Details"; collapsible: true; width: 260; height: 140
                    Txt { text: "Panel body"; x: Theme.pad; y: Theme.pad } }
                Panel { width: 260; implicitHeight: 160; height: 160
                    Section { title: "Transform"; width: parent.width
                        Txt { text: "Section body"; x: Theme.pad } } }
                EmptyState { width: 260; height: 180; title: "No media yet"; hint: "Import clips to begin"
                             Btn { text: "Import"; icon: "download"; variant: "primary" } }
                SplitPane { width: 320; height: 120; orientation: Qt.Horizontal; storeKey: "gallery.split"
                    Rectangle { color: Theme.panel; SplitView.preferredWidth: 140; SplitView.minimumWidth: 40 }
                    Rectangle { color: Theme.raised; SplitView.fillWidth: true } }
            }

            GallerySection {
                title: "Feedback"
                Progress { width: 300; value: 0.4; label: "Exporting"; cancellable: true }
                Progress { width: 300; indeterminate: true; label: "Analysing" }
                ProgressRing { value: 0.65; cancellable: true }
                ProgressRing { indeterminate: true; size: 40 }
                Toast { text: "Project saved"; kind: "success" }
                Toast { text: "Export failed"; kind: "error"; actionText: "Retry" }
                Toast { text: "Proxy ready"; kind: "info" }
                Btn { text: "Dialog"; onActivated: dialog.open() }
                Btn { text: "Sheet"; onActivated: sheet.open() }
                Btn { text: "Shortcuts"; onActivated: shortcuts.open() }
                Rectangle {
                    width: 160; height: 60; radius: Theme.radiusSmall; color: Theme.field
                    border.width: Theme.borderWidth; border.color: Theme.border
                    Txt { anchors.centerIn: parent; text: "Right-click or long-press"; small: true; muted: true }
                    ContextMenu { model: [{ label: "Copy", shortcut: "Ctrl+C" }, { separator: true }, { label: "Delete", danger: true }]; name: "Example menu" }
                }
                Modal { id: dialog; title: "Delete clip?"; acceptText: "Delete"; destructive: true
                        Txt { text: "This removes the clip from the timeline."; anchors.left: parent.left; anchors.right: parent.right; anchors.margins: Theme.pad; wrapMode: Text.WordWrap; elide: Text.ElideNone } }
                BottomSheet { id: sheet; title: "Media"; heightFraction: 0.5 }
                ShortcutSheet { id: shortcuts }
            }

            GallerySection {
                title: "Touch patterns"
                Column {
                    width: 320
                    spacing: Theme.space1
                    ActionRow { width: parent.width; icon: "captions"; title: "Import captions"; subtitle: "SRT, VTT, LRC or ASS file" }
                    ActionRow { width: parent.width; icon: "trash"; title: "Remove all captions"; danger: true; chevron: false }
                    ActionRow { width: parent.width; icon: "volume-2"; title: "Extract audio"; subtitle: "Select a clip first"; enabled: false }
                    StackedSlider { width: parent.width; label: "Opacity"; from: 0; to: 1; value: 0.6; defaultValue: 1
                                    keyframeable: true }
                }
                OptionGrid { width: 320; height: 190; name: "Filter tiles"; noneLabel: "None"; current: "b"; icon: "blend"
                             model: [{ id: "a", name: "Vivid" }, { id: "b", name: "Noir" }, { id: "c", name: "Warm" }] }
                MediaCell { title: "tap to add.mp4"; addable: true; duration: 12 * Format.ticksPerSecond }
                Btn { text: "New project sheet"; onActivated: newProject.open() }
                Btn { text: "Export sheet"; onActivated: exportSheet.open() }
                Btn { text: "Import sheet"; onActivated: importSheet.open() }
                NewProjectSheet { id: newProject
                    presets: [{ id: "v", label: "9:16", ratio_w: 9, ratio_h: 16, width: 1080, height: 1920 },
                              { id: "h", label: "16:9", ratio_w: 16, ratio_h: 9, width: 1920, height: 1080 },
                              { id: "s", label: "1:1", ratio_w: 1, ratio_h: 1, width: 1920, height: 1920 }] }
                ImportSheet { id: importSheet }
                ExportSheet { id: exportSheet
                    presets: [{ id: "mp4_h264", label: "MP4 (H.264)", extension: "mp4", kind: "video" }]
                    resolutions: [720, 1080, 2160] }
            }

            GallerySection {
                title: "Media pool"
                MediaCell { title: "beach.mp4"; duration: 12 * Format.ticksPerSecond }
                MediaCell { title: "selected.mp4"; selected: true; duration: 65 * Format.ticksPerSecond }
                MediaCell { title: "song.mp3"; kind: "audio"; duration: 180 * Format.ticksPerSecond }
                MediaCell { title: "loading.mov"; loading: true }
                MediaCell { title: "gone.mp4"; missing: true }
            }

            GallerySection {
                title: "Timeline parts"
                Column {
                    spacing: Theme.space2
                    Ruler { width: 520; pixelsPerSecond: 100; markers: [{ id: "m", at: 2 * Format.ticksPerSecond, label: "Beat" }] }
                    Row {
                        spacing: Theme.space2
                        TrackHeader { width: 176; height: Theme.trackHeight; title: "Main"; kind: "video" }
                        TrackHeader { width: 176; height: Theme.trackHeight; title: "Music"; kind: "audio"; muted: true }
                        TrackHeader { width: 56; height: Theme.trackHeight; title: "Overlay"; kind: "overlay" }
                    }
                    Row {
                        spacing: Theme.space2
                        ClipItem { label: "Intro"; kind: "video"; duration: 2 * Format.ticksPerSecond; selected: true }
                        ClipItem { label: "Sticker"; kind: "overlay"; duration: 2 * Format.ticksPerSecond }
                        ClipItem { label: "Title"; kind: "text"; duration: 2 * Format.ticksPerSecond }
                        ClipItem { label: "Music"; kind: "audio"; duration: 3 * Format.ticksPerSecond; peaks: [0.2, 0.7, 0.4, 0.9, 0.3, 0.6, 0.2, 0.8, 0.5, 0.3] }
                        ClipItem { label: "Locked"; kind: "video"; duration: 2 * Format.ticksPerSecond; locked: true }
                    }
                    Row {
                        spacing: Theme.space4
                        MarkerFlag { label: "Beat" }
                        Timecode { ticks: 5 * Format.ticksPerSecond + 7 * 23520000; large: true }
                        Item { width: 20; height: 64; Playhead { height: 64 } }
                        Item { width: 20; height: 64; SnapGuide { height: 64; visible: true } }
                        WaveformView { width: 160; height: 40; peaks: [0.2, 0.8, 0.5, 1, 0.3, 0.6, 0.9, 0.4] }
                    }
                }
                TimelineView {
                    width: 360
                    height: 160
                    tracks: []
                    Accessible.name: "Empty timeline"
                }
            }

            GallerySection {
                title: "Timeline"
                note: "Drag, trim, split (Ctrl+B), snap, marquee, zoom (Ctrl+wheel), pan. The gallery applies each edit to its own model."
                TimelineView {
                    id: timeline
                    width: Math.min(root.width - 2 * Theme.space4, 1200)
                    height: 300
                    tracks: root.tracks
                    playhead: root.playhead
                    duration: 30 * Format.ticksPerSecond
                    pixelsPerSecond: 60
                    onSeekRequested: t => root.playhead = t
                    onClipMoved: (id, from, to, start) => root.tracks = TimelineMath.applyMove(root.tracks, id, to, start)
                    onClipTrimmed: (id, edge, start, duration) => root.tracks = TimelineMath.applyTrim(root.tracks, id, edge, start, duration)
                    onClipsSplit: (ids, at) => ids.forEach(function (id) {
                        root.tracks = TimelineMath.applySplit(root.tracks, id, at, id + "-" + at)
                    })
                    onClipsMoved: (ids, delta) => ids.forEach(function (id) {
                        var hit = TimelineMath.find(root.tracks, id)
                        root.tracks = TimelineMath.applyMove(root.tracks, id, root.tracks[hit.track].id, hit.clip.start + delta)
                    })
                    onDeleteRequested: ids => root.tracks = TimelineMath.applyDelete(root.tracks, ids)
                }
            }

            GallerySection {
                title: "Player and overlays"
                PlayerFrame {
                    id: player
                    width: 420; height: 460
                    aspect: 9 / 16
                    playing: root.playing
                    position: root.playhead
                    duration: 30 * Format.ticksPerSecond
                    onPlayToggled: p => root.playing = p
                    onSeekRequested: t => root.playhead = t
                    onStepRequested: n => root.playhead = Math.max(0, root.playhead + n * 23520000)
                    Rectangle { anchors.fill: parent; color: Theme.clipVideo }
                    TransformOverlay {
                        x: 40; y: 120; width: 160; height: 100
                        reference: parent
                        onTranslated: (dx, dy) => { x += dx; y += dy }
                    }
                }
                Item {
                    width: 360; height: 300
                    Rectangle { anchors.fill: parent; color: Theme.stage; border.width: Theme.borderWidth; border.color: Theme.border }
                    MaskOverlay {
                        x: 80; y: 80; width: 200; height: 120; shape: "circle"
                        reference: parent
                        onTranslated: (dx, dy) => { x += dx; y += dy }
                        onResized: (dw, dh) => { x -= dw / 2; y -= dh / 2; width = Math.max(20, width + dw); height = Math.max(20, height + dh) }
                    }
                }
            }

            GallerySection {
                title: "Forms and models"
                ExportForm { width: 320; presets: [{ id: "mp4-h264", label: "MP4 (H.264)", extension: "mp4", kind: "video" }] }
                Column {
                    spacing: Theme.space2
                    ModelRow { title: "Speech to text, small"; detail: "466 MB, MIT"; width: 380 }
                    ModelRow { title: "Background removal"; detail: "44 MB, Apache-2.0"; status: "installed"; width: 380 }
                    ModelRow { title: "Denoise"; detail: "12 MB"; status: "downloading"; progress: 0.45; width: 380 }
                    ModelRow { title: "Upscaler"; status: "error"; message: "Download interrupted"; width: 380 }
                }
                Row {
                    spacing: Theme.space2
                    ShortcutHint { keys: "Ctrl+B" }
                    ShortcutHint { keys: "Cmd+Shift+Z" }
                    ShortcutHint { keys: "Space" }
                }
            }
        }
    }
}
