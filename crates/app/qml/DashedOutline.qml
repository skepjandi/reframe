import QtQuick
import QtQuick.Shapes

// A dashed rounded outline that marks a drop target (the empty timeline). Decorative: the hint
// text it surrounds carries the meaning. Properties: stroke (color), boxRadius.
Shape {
    id: root
    property color stroke: Theme.outline
    property real boxRadius: Theme.radius
    preferredRendererType: Shape.CurveRenderer
    asynchronous: true
    Accessible.ignored: true

    ShapePath {
        fillColor: Theme.transparent
        strokeColor: root.stroke
        strokeWidth: Theme.borderWidth
        dashPattern: [8, 6]
        capStyle: ShapePath.RoundCap
        startX: root.boxRadius
        startY: 0
        PathLine { x: root.width - root.boxRadius; y: 0 }
        PathArc { x: root.width; y: root.boxRadius; radiusX: root.boxRadius; radiusY: root.boxRadius }
        PathLine { x: root.width; y: root.height - root.boxRadius }
        PathArc { x: root.width - root.boxRadius; y: root.height; radiusX: root.boxRadius; radiusY: root.boxRadius }
        PathLine { x: root.boxRadius; y: root.height }
        PathArc { x: 0; y: root.height - root.boxRadius; radiusX: root.boxRadius; radiusY: root.boxRadius }
        PathLine { x: 0; y: root.boxRadius }
        PathArc { x: root.boxRadius; y: 0; radiusX: root.boxRadius; radiusY: root.boxRadius }
    }
}
