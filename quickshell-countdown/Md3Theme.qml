pragma Singleton

import Quickshell
import QtQuick

// Material Design 3 palettes (light + dark) generated from a blue seed
// (#0061A4) via Google's material-color-utilities, plus the MD3 type scale.
//
// The active palette follows `Qt.styleHints.colorScheme` (light/dark), which on
// KDE Plasma tracks the system color scheme and updates live when it changes.
//
// Note: MD3 calls the content colors "onPrimary", "onSurface", etc. Those names
// start with `on` + uppercase, which QML reserves for signal handlers, so they
// are named `<role>On` here instead (e.g. `primaryOn` == MD3 "onPrimary").
Singleton {
    property bool isDark: Qt.styleHints.colorScheme === Qt.Dark

    // Fallback poll: some platform themes don't emit the color-scheme change
    // signal reliably, so re-check periodically to keep light/dark in sync.
    Timer {
        interval: 2000
        running: true
        repeat: true
        onTriggered: {
            const d = Qt.styleHints.colorScheme === Qt.Dark
            if (isDark !== d) isDark = d
        }
    }

    // =========================================================================
    // Light palette
    // =========================================================================
    readonly property color lightPrimary: "#0061A4"
    readonly property color lightPrimaryOn: "#FFFFFF"
    readonly property color lightPrimaryContainer: "#D1E4FF"
    readonly property color lightPrimaryContainerOn: "#001D36"

    readonly property color lightSecondary: "#535F70"
    readonly property color lightSecondaryOn: "#FFFFFF"
    readonly property color lightSecondaryContainer: "#D7E3F8"
    readonly property color lightSecondaryContainerOn: "#101C2B"

    readonly property color lightTertiary: "#6B5778"
    readonly property color lightTertiaryOn: "#FFFFFF"
    readonly property color lightTertiaryContainer: "#F3DAFF"
    readonly property color lightTertiaryContainerOn: "#251431"

    readonly property color lightError: "#BA1A1A"
    readonly property color lightErrorOn: "#FFFFFF"
    readonly property color lightErrorContainer: "#FFDAD6"
    readonly property color lightErrorContainerOn: "#410002"

    readonly property color lightBackground: "#FDFCFF"
    readonly property color lightBackgroundOn: "#1A1C1E"
    readonly property color lightSurface: "#FDFCFF"
    readonly property color lightSurfaceOn: "#1A1C1E"
    readonly property color lightSurfaceVariant: "#DFE2EB"
    readonly property color lightSurfaceVariantOn: "#43474E"
    readonly property color lightOutline: "#73777F"
    readonly property color lightOutlineVariant: "#C3C6CF"

    readonly property color lightSurfaceContainerLowest: "#FFFFFF"
    readonly property color lightSurfaceContainerLow: "#F4F3F7"
    readonly property color lightSurfaceContainer: "#EEEDF1"
    readonly property color lightSurfaceContainerHigh: "#E8E8EB"
    readonly property color lightSurfaceContainerHighest: "#E2E2E6"

    readonly property color lightInverseSurface: "#2F3033"
    readonly property color lightInverseSurfaceOn: "#F1F0F4"
    readonly property color lightInversePrimary: "#9FCAFF"

    // =========================================================================
    // Dark palette
    // =========================================================================
    readonly property color darkPrimary: "#9FCAFF"
    readonly property color darkPrimaryOn: "#003258"
    readonly property color darkPrimaryContainer: "#00497D"
    readonly property color darkPrimaryContainerOn: "#D1E4FF"

    readonly property color darkSecondary: "#BBC7DB"
    readonly property color darkSecondaryOn: "#253140"
    readonly property color darkSecondaryContainer: "#3B4858"
    readonly property color darkSecondaryContainerOn: "#D7E3F8"

    readonly property color darkTertiary: "#D7BEE4"
    readonly property color darkTertiaryOn: "#3B2948"
    readonly property color darkTertiaryContainer: "#523F5F"
    readonly property color darkTertiaryContainerOn: "#F3DAFF"

    readonly property color darkError: "#FFB4AB"
    readonly property color darkErrorOn: "#690005"
    readonly property color darkErrorContainer: "#93000A"
    readonly property color darkErrorContainerOn: "#FFB4AB"

    readonly property color darkBackground: "#1A1C1E"
    readonly property color darkBackgroundOn: "#E2E2E6"
    readonly property color darkSurface: "#1A1C1E"
    readonly property color darkSurfaceOn: "#E2E2E6"
    readonly property color darkSurfaceVariant: "#43474E"
    readonly property color darkSurfaceVariantOn: "#C3C6CF"
    readonly property color darkOutline: "#8D9199"
    readonly property color darkOutlineVariant: "#43474E"

    readonly property color darkSurfaceContainerLowest: "#0D0E11"
    readonly property color darkSurfaceContainerLow: "#1A1C1E"
    readonly property color darkSurfaceContainer: "#1E2022"
    readonly property color darkSurfaceContainerHigh: "#282A2D"
    readonly property color darkSurfaceContainerHighest: "#333538"

    readonly property color darkInverseSurface: "#E2E2E6"
    readonly property color darkInverseSurfaceOn: "#2F3033"
    readonly property color darkInversePrimary: "#0061A4"

    // =========================================================================
    // Active roles (switch with light/dark)
    // =========================================================================
    readonly property color primary: isDark ? darkPrimary : lightPrimary
    readonly property color primaryOn: isDark ? darkPrimaryOn : lightPrimaryOn
    readonly property color primaryContainer: isDark ? darkPrimaryContainer : lightPrimaryContainer
    readonly property color primaryContainerOn: isDark ? darkPrimaryContainerOn : lightPrimaryContainerOn

    readonly property color secondary: isDark ? darkSecondary : lightSecondary
    readonly property color secondaryOn: isDark ? darkSecondaryOn : lightSecondaryOn
    readonly property color secondaryContainer: isDark ? darkSecondaryContainer : lightSecondaryContainer
    readonly property color secondaryContainerOn: isDark ? darkSecondaryContainerOn : lightSecondaryContainerOn

    readonly property color tertiary: isDark ? darkTertiary : lightTertiary
    readonly property color tertiaryOn: isDark ? darkTertiaryOn : lightTertiaryOn
    readonly property color tertiaryContainer: isDark ? darkTertiaryContainer : lightTertiaryContainer
    readonly property color tertiaryContainerOn: isDark ? darkTertiaryContainerOn : lightTertiaryContainerOn

    readonly property color error: isDark ? darkError : lightError
    readonly property color errorOn: isDark ? darkErrorOn : lightErrorOn
    readonly property color errorContainer: isDark ? darkErrorContainer : lightErrorContainer
    readonly property color errorContainerOn: isDark ? darkErrorContainerOn : lightErrorContainerOn

    readonly property color background: isDark ? darkBackground : lightBackground
    readonly property color backgroundOn: isDark ? darkBackgroundOn : lightBackgroundOn
    readonly property color surface: isDark ? darkSurface : lightSurface
    readonly property color surfaceOn: isDark ? darkSurfaceOn : lightSurfaceOn
    readonly property color surfaceVariant: isDark ? darkSurfaceVariant : lightSurfaceVariant
    readonly property color surfaceVariantOn: isDark ? darkSurfaceVariantOn : lightSurfaceVariantOn
    readonly property color outline: isDark ? darkOutline : lightOutline
    readonly property color outlineVariant: isDark ? darkOutlineVariant : lightOutlineVariant

    readonly property color surfaceContainerLowest: isDark ? darkSurfaceContainerLowest : lightSurfaceContainerLowest
    readonly property color surfaceContainerLow: isDark ? darkSurfaceContainerLow : lightSurfaceContainerLow
    readonly property color surfaceContainer: isDark ? darkSurfaceContainer : lightSurfaceContainer
    readonly property color surfaceContainerHigh: isDark ? darkSurfaceContainerHigh : lightSurfaceContainerHigh
    readonly property color surfaceContainerHighest: isDark ? darkSurfaceContainerHighest : lightSurfaceContainerHighest

    readonly property color inverseSurface: isDark ? darkInverseSurface : lightInverseSurface
    readonly property color inverseSurfaceOn: isDark ? darkInverseSurfaceOn : lightInverseSurfaceOn
    readonly property color inversePrimary: isDark ? darkInversePrimary : lightInversePrimary

    readonly property color shadow: "#000000"

    // =========================================================================
    // 可调节的遮罩 / 磨砂参数（0–100，直接改数字即可，保存后热重载生效）
    // =========================================================================
    // 遮罩强度：背景图之上叠加的那层深浅遮罩的不透明度。
    //   深色模式自动用「黑色遮罩」，浅色模式自动用「白色遮罩」。
    //   0  = 无遮罩（图片保持原样）
    //   100 = 完全遮住（图片几乎不可见）
    readonly property int scrimStrength: 30

    // 卡片不透明度：没有背景图时，磨砂卡片底色的不透明度。
    //   0   = 全透明（几乎只能看到桌面/模糊）
    //   100 = 完全不透明（纯色卡片）
    readonly property int cardOpacity: 70

    readonly property color scrimOverlay: isDark
        ? Qt.rgba(0, 0, 0, scrimStrength / 100.0)
        : Qt.rgba(1, 1, 1, scrimStrength / 100.0)

    readonly property color cardBackground: Qt.rgba(
        surfaceContainerHigh.r,
        surfaceContainerHigh.g,
        surfaceContainerHigh.b,
        cardOpacity / 100.0)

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

    // ---- Fonts ----
    // 全局字体：组件里所有文字统一从这里取，改这一处即可全局生效。
    // 留空 "" 表示使用系统默认字体；常用中文字体如 "Noto Sans CJK SC"。
    // readonly property string fontFamily: "Noto Sans CJK SC"

    readonly property string fontFamily: "MiSans"

    // readonly property string fontFamily: "Sarasa UI SC"

    // ---- Shape ----
    readonly property int radiusExtraLarge: 20 // 控制组件外框圆角
    readonly property int radiusLarge: 16
    readonly property int radiusMedium: 12
    readonly property int radiusSmall: 8
    readonly property int radiusFull: 999
}
