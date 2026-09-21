import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import QtQuick
import QtQuick.Controls
import Qt5Compat.GraphicalEffects

// A countdown (倒数日) desktop widget anchored to the bottom-right corner.
//
// Click the card to edit the event title and target date. Settings are
// persisted as JSON next to this shell (countdown.json) via a FileView +
// JsonAdapter, so they survive restarts and live reloads.
//
// Performance notes:
// - The countdown only needs calendar days, so it refreshes once per day
//   (a timer fires just after midnight) instead of on a 1-second interval.
// - Derived strings/values are memoized reactive properties, so they are
//   computed once per change and not re-run on every binding evaluation.
Scope {
    id: root

    // =========================================================================
    // Persistent settings
    // =========================================================================
    FileViewInternal {
        id: config
        __path: Quickshell.shellPath("countdown.json")
        __printErrors: false          // avoid "file not found" noise on first run
        watchChanges: true
        onFileChanged: reload()
        onAdapterUpdated: writeAdapter()

        JsonAdapter {
            id: cfg
            property string title: "新年"
            property string targetDate: "2026-01-01"
            property string backgroundImage: ""
        }
    }

    // =========================================================================
    // Current day (refreshed once per day, just after midnight)
    // =========================================================================
    function startOfTodayMs(): real {
        const n = new Date()
        return new Date(n.getFullYear(), n.getMonth(), n.getDate()).getTime()
    }

    property real todayMs: startOfTodayMs()

    function msUntilNextMidnight(): real {
        const now = new Date()
        const next = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1)
        return next.getTime() - now.getTime() + 1000   // +1s to land past midnight
    }

    Timer {
        id: dayTimer
        interval: root.msUntilNextMidnight()
        running: true
        repeat: false
        onTriggered: {
            root.todayMs = startOfTodayMs()
            dayTimer.interval = root.msUntilNextMidnight()
            dayTimer.restart()
        }
    }

    // =========================================================================
    // Editing state
    // =========================================================================
    property bool editing: false
    property string formTitle: ""
    property string formDate: ""
    property string formImage: ""
    property string formError: ""

    // =========================================================================
    // Date helpers / derived state (memoized properties)
    // =========================================================================
    function isValidDateString(s): bool {
        const p = s.split("-").map(Number)
        if (p.length !== 3) return false
        if (!(p[0] >= 1900 && p[0] <= 9999)) return false
        if (!(p[1] >= 1 && p[1] <= 12)) return false
        if (!(p[2] >= 1 && p[2] <= 31)) return false
        const d = new Date(p[0], p[1] - 1, p[2])
        return d.getFullYear() === p[0] && d.getMonth() === p[1] - 1 && d.getDate() === p[2]
    }

    readonly property bool validTarget: isValidDateString(cfg.targetDate)

    readonly property real targetMs: {
        const p = cfg.targetDate.split("-").map(Number)
        return new Date(p[0], (p[1] || 1) - 1, p[2] || 1).getTime()
    }

    // Calendar-day difference (today == 0, tomorrow == 1, yesterday == -1, ...).
    readonly property int dayDiff: validTarget ? Math.round((targetMs - todayMs) / 86400000) : 0

    readonly property string daysLabel: {
        if (!validTarget) return "—"
        if (dayDiff === 0) return "今天"
        return "" + Math.abs(dayDiff)
    }

    readonly property bool showUnit: validTarget && dayDiff !== 0

    readonly property bool hasBackgroundImage: cfg.backgroundImage !== ""

    // =========================================================================
    // Editing actions
    // =========================================================================
    function beginEdit() {
        formTitle = cfg.title
        formDate = cfg.targetDate
        formImage = cfg.backgroundImage
        formError = ""
        editing = true
        Qt.callLater(function () { titleField.forceActiveFocus() })
    }

    function cancelEdit() {
        editing = false
        formError = ""
    }

    function saveEdit() {
        const raw = formDate.trim()
        if (!isValidDateString(raw)) {
            formError = "日期格式无效，请使用 YYYY-MM-DD"
            return
        }
        cfg.title = formTitle.trim() === "" ? "倒数日" : formTitle.trim()
        cfg.targetDate = raw
        cfg.backgroundImage = formImage.trim()
        editing = false
        formError = ""
    }

    // =========================================================================
    // Window
    // =========================================================================
    PanelWindow {
        id: window
        anchors {
            bottom: true
            right: true
        }
        margins {
            bottom: 24
            right: 24
        }
        exclusiveZone: 0
        // false = live on the desktop layer (behind windows, like a desktop widget).
        // Set true if you want it floating above every window instead.
        aboveWindows: false
        focusable: root.editing
        color: "transparent"

        // Frosted glass: blur the desktop behind the card. Requires the
        // compositor to support ext-background-effect-v1 (KWin 6.7+). Disabled
        // when a background image covers the card.
        BackgroundEffect.blurRegion: Region {
            item: root.hasBackgroundImage ? null : displayCard
            radius: Md3Theme.radiusExtraLarge
        }

        implicitWidth: 344
        implicitHeight: (root.editing ? editCard.height : displayCard.height) + 6

        // 组件阴影
        // Soft elevation shadow behind whichever card is visible.
        // Rectangle {
        //     id: shadow
        //     x: 0
        //     y: 6
        //     width: parent.width
        //     height: parent.height - 6
        //     radius: Md3Theme.radiusExtraLarge
        //     color: Qt.rgba(0, 0, 0, 0.35)
        // }

        // =====================================================================
        // Display card
        // =====================================================================
        Rectangle {
            id: displayCard
            x: 0
            y: 0
            width: parent.width
            visible: !root.editing
            // Translucent frosted glass when no image; transparent when the
            // blurred image below provides the background.
            color: root.hasBackgroundImage ? "transparent" : Md3Theme.cardBackground
            radius: Md3Theme.radiusExtraLarge
            border.width: 1
            border.color: Md3Theme.outlineVariant

            height: displayCol.height + 48

            // Background image layer (blurred + masked to rounded corners).
            Item {
                id: bgLayer
                anchors.fill: parent
                visible: root.hasBackgroundImage

                Image {
                    id: bgImage
                    anchors.fill: parent
                    source: cfg.backgroundImage
                    fillMode: Image.PreserveAspectCrop
                    visible: false
                    asynchronous: true
                }

                GaussianBlur {
                    id: bgBlur
                    anchors.fill: parent
                    source: bgImage
                    radius: 16
                    samples: 33
                    visible: false
                    cached: true // 缓存，减少计算占用
                }

                // Clip the blurred image to the card's rounded corners.
                OpacityMask {
                    anchors.fill: parent
                    source: bgBlur
                    maskSource: bgMask
                }

                // Rounded white mask (hidden; sampled by OpacityMask).
                Rectangle {
                    id: bgMask
                    anchors.fill: parent
                    radius: Md3Theme.radiusExtraLarge
                    color: "white"
                    visible: false
                }

                // Scrim for text legibility over the image (light/dark aware).
                Rectangle {
                    anchors.fill: parent
                    radius: Md3Theme.radiusExtraLarge
                    color: Md3Theme.scrimOverlay
                }
            }

            Column {
                id: displayCol
                x: 24
                y: 24
                width: parent.width - 48
                spacing: 10

                // Event title
                Text {
                    id: titleText
                    width: parent.width
                    horizontalAlignment: Text.AlignHCenter
                    text: cfg.title
                    font.family: Md3Theme.fontFamily
                    color: Md3Theme.surfaceOn
                    font.pixelSize: Md3Theme.fsTitleLarge
                    font.weight: Font.Bold
                    elide: Text.ElideRight
                    maximumLineCount: 1
                }

                // Hero: big day count + "天" unit.
                // The unit is baseline-anchored to the number so both glyphs sit
                // on the same text baseline, and the whole pair is centered.
                Item {
                    id: hero
                    width: parent.width
                    height: numberText.implicitHeight

                    readonly property real pairWidth:
                        numberText.implicitWidth + (root.showUnit ? 6 + unitText.implicitWidth : 0)

                    Text {
                        id: numberText
                        x: (parent.width - parent.pairWidth) / 2
                        text: root.daysLabel
                        font.family: Md3Theme.fontFamily
                        color: Md3Theme.primary
                        font.pixelSize: Md3Theme.fsDisplayLarge
                        font.weight: Font.Bold
                    }

                    Text {
                        id: unitText
                        visible: root.showUnit
                        text: "天"
                        font.family: Md3Theme.fontFamily
                        anchors.baseline: numberText.baseline
                        anchors.left: numberText.right
                        anchors.leftMargin: 6
                        color: Md3Theme.surfaceVariantOn
                        font.pixelSize: Md3Theme.fsHeadlineSmall
                        font.weight: Font.Bold
                    }
                }
            }

            MouseArea {
                anchors.fill: parent
                onClicked: root.beginEdit()
            }
        }

        // =====================================================================
        // Edit card
        // =====================================================================
        Rectangle {
            id: editCard
            x: 0
            y: 0
            width: parent.width
            visible: root.editing
            color: Md3Theme.surfaceContainerHigh
            radius: Md3Theme.radiusExtraLarge
            border.width: 1
            border.color: Md3Theme.outlineVariant

            height: editCol.height + 48

            Column {
                id: editCol
                x: 24
                y: 24
                width: parent.width - 48
                spacing: 12

                Text {
                    width: parent.width
                    horizontalAlignment: Text.AlignHCenter
                    text: "设置倒数日"
                    font.family: Md3Theme.fontFamily
                    color: Md3Theme.surfaceOn
                    font.pixelSize: Md3Theme.fsTitleLarge
                    font.weight: Font.DemiBold
                }

                // Title field
                TextField {
                    id: titleField
                    width: parent.width
                    text: root.formTitle
                    font.family: Md3Theme.fontFamily
                    onTextChanged: root.formTitle = text
                    placeholderText: "事件名称，例如：新年"
                    color: Md3Theme.surfaceOn
                    placeholderTextColor: Md3Theme.surfaceVariantOn
                    font.pixelSize: Md3Theme.fsBodyLarge
                    leftPadding: 16
                    rightPadding: 16
                    topPadding: 14
                    bottomPadding: 14
                    background: Rectangle {
                        radius: Md3Theme.radiusSmall
                        color: Md3Theme.surfaceContainerHighest
                        border.width: 1
                        border.color: Md3Theme.outline
                    }
                }

                // Date field
                TextField {
                    id: dateField
                    width: parent.width
                    text: root.formDate
                    font.family: Md3Theme.fontFamily
                    onTextChanged: root.formDate = text
                    placeholderText: "目标日期，例如：2026-01-01"
                    color: Md3Theme.surfaceOn
                    placeholderTextColor: Md3Theme.surfaceVariantOn
                    font.pixelSize: Md3Theme.fsBodyLarge
                    leftPadding: 16
                    rightPadding: 16
                    topPadding: 14
                    bottomPadding: 14
                    validator: RegularExpressionValidator {
                        regularExpression: /^[0-9]{0,4}(-[0-9]{0,2}(-[0-9]{0,2})?)?$/
                    }
                    background: Rectangle {
                        radius: Md3Theme.radiusSmall
                        color: Md3Theme.surfaceContainerHighest
                        border.width: 1
                        border.color: dateField.activeFocus ? Md3Theme.primary : Md3Theme.outline
                    }
                    onAccepted: root.saveEdit()
                }

                // Background image field
                TextField {
                    id: imageField
                    width: parent.width
                    text: root.formImage
                    font.family: Md3Theme.fontFamily
                    onTextChanged: root.formImage = text
                    placeholderText: "背景图片路径（可选）"
                    color: Md3Theme.surfaceOn
                    placeholderTextColor: Md3Theme.surfaceVariantOn
                    font.pixelSize: Md3Theme.fsBodyLarge
                    leftPadding: 16
                    rightPadding: 16
                    topPadding: 14
                    bottomPadding: 14
                    background: Rectangle {
                        radius: Md3Theme.radiusSmall
                        color: Md3Theme.surfaceContainerHighest
                        border.width: 1
                        border.color: Md3Theme.outline
                    }
                }

                // Validation error
                Text {
                    visible: root.formError !== ""
                    width: parent.width
                    text: root.formError
                    font.family: Md3Theme.fontFamily
                    color: Md3Theme.error
                    font.pixelSize: Md3Theme.fsBodyMedium
                    wrapMode: Text.Wrap
                }

                // Action row
                Row {
                    width: parent.width
                    spacing: 12

                    // Cancel (text button)
                    Rectangle {
                        width: (parent.width - 12) / 2
                        height: 40
                        radius: Md3Theme.radiusFull
                        color: "transparent"
                        Text {
                            anchors.centerIn: parent
                            text: "取消"
                            font.family: Md3Theme.fontFamily
                            color: Md3Theme.primary
                            font.pixelSize: Md3Theme.fsBodyLarge
                            font.weight: Font.Medium
                        }
                        MouseArea {
                            anchors.fill: parent
                            onClicked: root.cancelEdit()
                        }
                    }

                    // Save (filled button)
                    Rectangle {
                        width: (parent.width - 12) / 2
                        height: 40
                        radius: Md3Theme.radiusFull
                        color: Md3Theme.primary
                        Text {
                            anchors.centerIn: parent
                            text: "保存"
                            font.family: Md3Theme.fontFamily
                            color: Md3Theme.primaryOn
                            font.pixelSize: Md3Theme.fsBodyLarge
                            font.weight: Font.Medium
                        }
                        MouseArea {
                            anchors.fill: parent
                            onClicked: root.saveEdit()
                        }
                    }
                }
            }
        }
    }
}
