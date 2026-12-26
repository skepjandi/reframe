import QtQuick
import QtQuick.Layouts

ColumnLayout {
    id: root
    property var inspector: ({})
    property var shapes: []
    signal shapePicked(string shape)
    signal cleared
    signal propertyEdited(string path, var value)
    spacing: Theme.space2
    OptionGrid {
        Layout.fillWidth: true
        Layout.fillHeight: true
        name: qsTr("Mask shape")
        icon: "vector-square"
        noneLabel: qsTr("None")
        model: root.shapes.map(function(shape) { return {id: shape, name: Format.label(shape), shape: shape === "rectangle" ? "rectangle" : shape} })
        current: root.inspector.mask ? root.inspector.mask.shape : ""
        onPicked: shape => root.shapePicked(shape)
        onCleared: root.cleared()
    }
    ParamSlider {
        visible: !!root.inspector.mask
        Layout.fillWidth: true
        label: qsTr("Feather")
        from: 0
        to: 100
        step: 1
        decimals: 0
        follows: root.valueFor("mask.feather", 0)
        defaultValue: 0
        suffix: "%"
        onMoved: value => root.propertyEdited("mask.feather", value)
    }
    ParamSlider {
        visible: !!root.inspector.mask
        Layout.fillWidth: true
        label: qsTr("Expansion")
        from: -100
        to: 100
        step: 1
        decimals: 0
        follows: root.valueFor("mask.expansion", 0)
        defaultValue: 0
        suffix: "%"
        onMoved: value => root.propertyEdited("mask.expansion", value)
    }
    ParamSlider {
        visible: !!root.inspector.mask && root.inspector.mask.shape === "rectangle"
        Layout.fillWidth: true
        label: qsTr("Roundness")
        from: 0
        to: 1
        step: 0.01
        decimals: 2
        follows: root.valueFor("mask.roundness", 0)
        defaultValue: 0
        onMoved: value => root.propertyEdited("mask.roundness", value)
    }
    Check {
        visible: !!root.inspector.mask
        name: qsTr("Invert mask")
        text: qsTr("Invert mask")
        follows: root.inspector.mask ? root.inspector.mask.invert : false
        onToggled: value => root.propertyEdited("mask.invert", value)
    }
    function valueFor(path, fallback) {
        for (var i = 0; i < inspector.sections.length; i++)
            for (var j = 0; j < inspector.sections[i].properties.length; j++)
                if (inspector.sections[i].properties[j].path === path)
                    return Number(inspector.sections[i].properties[j].value)
        return fallback
    }
}
