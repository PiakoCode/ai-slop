import QtQuick
import QtQuick.Shapes

// Apple-style "squircle": a rounded rectangle whose corners follow a
// superellipse (|x|^n + |y|^n = 1, n ≈ 5). Unlike a plain circular arc, the
// curvature ramps up smoothly from the straight edges, so the transition from
// straight edge to corner looks much more natural (this is what Apple uses).
Shape {
    id: root

    antialiasing: true
    smooth: true

    property color fillColor: "transparent"
    property color borderColor: "transparent"
    property real borderWidth: 0
    property real cornerRadius: 20
    property real exponent: 3          // Apple ≈ 5; 2 would be a circular arc
    property int segments: 50          // path smoothness (per corner)

    // SVG path of the squircle, regenerated when geometry or params change.
    readonly property string pathData: {
        const w = root.width
        const h = root.height
        const r = Math.max(0, Math.min(root.cornerRadius, w / 2, h / 2))
        const n = root.exponent
        const seg = root.segments
        const halfPi = Math.PI / 2

        let d = "M " + r + " 0 L " + (w - r) + " 0"

        // Top-right corner (angle -90° -> 0°)
        for (let i = 0; i <= seg; i++) {
            const a = -halfPi + (halfPi * i / seg)
            const ca = Math.cos(a), sa = Math.sin(a)
            d += " L " + ((w - r) + r * Math.sign(ca) * Math.pow(Math.abs(ca), 2 / n))
                 + " " + (r + r * Math.sign(sa) * Math.pow(Math.abs(sa), 2 / n))
        }
        d += " L " + w + " " + (h - r)

        // Bottom-right corner (0° -> 90°)
        for (let i = 0; i <= seg; i++) {
            const a = halfPi * i / seg
            const ca = Math.cos(a), sa = Math.sin(a)
            d += " L " + ((w - r) + r * Math.sign(ca) * Math.pow(Math.abs(ca), 2 / n))
                 + " " + ((h - r) + r * Math.sign(sa) * Math.pow(Math.abs(sa), 2 / n))
        }
        d += " L " + r + " " + h

        // Bottom-left corner (90° -> 180°)
        for (let i = 0; i <= seg; i++) {
            const a = halfPi + (halfPi * i / seg)
            const ca = Math.cos(a), sa = Math.sin(a)
            d += " L " + (r + r * Math.sign(ca) * Math.pow(Math.abs(ca), 2 / n))
                 + " " + ((h - r) + r * Math.sign(sa) * Math.pow(Math.abs(sa), 2 / n))
        }
        d += " L 0 " + r

        // Top-left corner (180° -> 270°)
        for (let i = 0; i <= seg; i++) {
            const a = Math.PI + (halfPi * i / seg)
            const ca = Math.cos(a), sa = Math.sin(a)
            d += " L " + (r + r * Math.sign(ca) * Math.pow(Math.abs(ca), 2 / n))
                 + " " + (r + r * Math.sign(sa) * Math.pow(Math.abs(sa), 2 / n))
        }
        d += " Z"
        return d
    }

    ShapePath {
        fillColor: root.fillColor
        strokeColor: root.borderColor
        strokeWidth: root.borderWidth
        joinStyle: ShapePath.BevelJoin

        PathSvg {
            path: root.pathData
        }
    }
}
