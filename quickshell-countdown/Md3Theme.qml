pragma Singleton

import Quickshell
import QtQuick

// Material Design 3 "Baseline" color scheme (dark) plus the MD3 type scale.
//
// Note: MD3 calls the content colors "onPrimary", "onSurface", etc. Those names
// start with `on` + uppercase, which QML reserves for signal handlers, so they
// are named `<role>On` here instead (e.g. `primaryOn` == MD3 "onPrimary").
Singleton {
    // ---- Core color roles ----
    readonly property color primary: "#D0BCFF"
    readonly property color primaryOn: "#381E72"
    readonly property color primaryContainer: "#4F378B"
    readonly property color primaryContainerOn: "#EADDFF"

    readonly property color secondary: "#CCC2DC"
    readonly property color secondaryOn: "#332D41"
    readonly property color secondaryContainer: "#4A4458"
    readonly property color secondaryContainerOn: "#E8DEF8"

    readonly property color tertiary: "#EFB8C8"
    readonly property color tertiaryOn: "#492532"
    readonly property color tertiaryContainer: "#633B48"
    readonly property color tertiaryContainerOn: "#FFD8E4"

    readonly property color error: "#F2B8B5"
    readonly property color errorOn: "#601410"
    readonly property color errorContainer: "#8C1D18"
    readonly property color errorContainerOn: "#F9DEDC"

    // ---- Surfaces ----
    readonly property color background: "#141218"
    readonly property color backgroundOn: "#E6E0E9"
    readonly property color surface: "#141218"
    readonly property color surfaceOn: "#E6E0E9"
    readonly property color surfaceVariant: "#49454F"
    readonly property color surfaceVariantOn: "#CAC4D0"
    readonly property color outline: "#938F99"
    readonly property color outlineVariant: "#49454F"

    readonly property color surfaceContainerLowest: "#0F0D13"
    readonly property color surfaceContainerLow: "#1D1B20"
    readonly property color surfaceContainer: "#211F26"
    readonly property color surfaceContainerHigh: "#2B2930"
    readonly property color surfaceContainerHighest: "#36343B"

    readonly property color inverseSurface: "#E6E0E9"
    readonly property color inverseSurfaceOn: "#322F35"
    readonly property color inversePrimary: "#6750A4"

    readonly property color shadow: "#000000"
    readonly property color scrim: "#000000"

    // ---- MD3 type scale (pixel sizes) ----
    readonly property int fsDisplayLarge: 57
    readonly property int fsDisplayMedium: 45
    readonly property int fsHeadlineMedium: 28
    readonly property int fsHeadlineSmall: 24
    readonly property int fsTitleLarge: 22
    readonly property int fsTitleMedium: 16
    readonly property int fsBodyLarge: 16
    readonly property int fsBodyMedium: 14
    readonly property int fsLabelMedium: 12

    // ---- Shape ----
    readonly property int radiusExtraLarge: 28
    readonly property int radiusLarge: 16
    readonly property int radiusMedium: 12
    readonly property int radiusSmall: 8
    readonly property int radiusFull: 999
}
