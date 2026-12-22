import AppKit
import SwiftUI

public enum Theme {

  public static let sidebar = Color(light: 0xF5F5F7, dark: 0x0B0C0E)
  public static let window = Color(light: 0xFBFBFC, dark: 0x0F1012)
  public static let card = Color(light: 0xFFFFFF, dark: 0x141518)
  public static let cardHover = Color(light: 0xF8F8FA, dark: 0x18191D)
  public static let rowHover = Color.neutralOverlay(0.05)
  public static let rowSelected = Color.neutralOverlay(0.07)
  public static let paletteRowSelected = Color.neutralOverlay(0.10)
  public static let paletteScrim = Color(light: 0x000000, dark: 0x050506, lightOpacity: 0.20, darkOpacity: 0.38)
  public static let popoverRowHover = Color.neutralOverlay(0.08)
  public static let groupBand = Color.neutralOverlay(0.025)
  public static let hairline = Color.neutralOverlay(0.06)
  public static let hairlineHighContrast = Color.neutralOverlay(0.12)
  public static let cardBorder = Color.neutralOverlay(0.07)
  public static let cardBorderStrong = Color.neutralOverlay(0.13)
  public static let cardSelectionRing = Color(nsColor: .controlAccentColor)
  /// Drawn inside `cardSelectionRing`. It is `inkTertiary` where the accent alone falls under 3:1 on `card`,
  /// and clear elsewhere.
  public static let cardSelectionRingBacking = Color(nsColor: NSColor(name: nil) { appearance in
    var environment = EnvironmentValues()
    environment.colorScheme = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? .dark : .light
    let needed = selectionRingNeedsBacking(
      accent: cardSelectionRing.resolve(in: environment), on: card.resolve(in: environment))
    return needed ? NSColor(Color(inkTertiary.resolve(in: environment))) : .clear
  })
  /// The backing of each row in a selection of several rows on Catch Up or in the sidebar's session lists.
  public static let rowMultiSelected = Color(nsColor: NSColor(name: nil) { appearance in
    let dark = appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
    return NSColor.controlAccentColor.withAlphaComponent(dark ? 0.16 : 0.12)
  })
  public static let field = Color.neutralOverlay(0.04)
  static let tagFill = Color.neutralOverlay(0.06)
  /// The dashes around an issue that a branch names, which is not the task's yet
  static let suggestionBorder = Color.neutralOverlay(0.20)
  public static let tile = Color(light: 0xEFEFF2, dark: 0x17181B)
  public static let markTile = Color(light: 0xE7E7EC, dark: 0x1F2024)
  public static let tileBorder = Color.neutralOverlay(0.08)
  /// The task detail's properties column.
  public static let properties = Color(light: 0xF5F5F7, dark: 0x0D0E10)
  /// Shades the page a swipe reveals, until it is fully uncovered.
  public static let swipeShade = Color(light: 0x000000, dark: 0x000000, lightOpacity: 0.12, darkOpacity: 0.28)
  /// Shadow on the leading edge of the page a swipe moves over the other.
  public static let swipeShadow = Color(light: 0x000000, dark: 0x000000, lightOpacity: 0.16, darkOpacity: 0.35)

  public static let ink = Color(light: 0x191A1F, dark: 0xEDEDEF)
  public static let inkBody = Color(light: 0x303139, dark: 0xD6D6DA)
  public static let inkNav = Color(light: 0x494B54, dark: 0xB4B5BB)
  public static let inkSecondary = Color(light: 0x565862, dark: 0xA0A1A8)
  public static let inkTertiary = Color(light: 0x676972, dark: 0x808189)
  public static let avatar = Color(light: 0xE6E7EC, dark: 0x26272C)
  public static let avatarInk = Color(light: 0x42444D, dark: 0xC8C9CE)

  public static let needsYou = Color(light: 0x9B4B12, dark: 0xF2994A)
  public static let blocked = Color(light: 0xC23D3D, dark: 0xEB5757)
  public static let blockedText = Color(light: 0xA82E2B, dark: 0xF08C84)
  public static let working = Color(light: 0x2169BD, dark: 0x4EA7FC)
  public static let waiting = Color(light: 0x676972, dark: 0x808189)
  public static let done = Color(light: 0x767781, dark: 0x63646A)
  /// Something the user asked for worked: setup checks and Copied. It is not a task status.
  public static let success = Color(light: 0x1D944F, dark: 0x2FA866)

  /// Opens a page in the browser. It is not a task status.
  static let link = Color(nsColor: .linkColor)

  /// Setup guide: an agent card that is picked or hovered, and its picked outline.
  public static let pickSelected = Color(light: 0xEBEBF0, dark: 0x17181C)
  public static let pickBorderSelected = Color.neutralOverlay(0.34)
  /// A card a dragged session would land on.
  public static let dropTarget = working.opacity(0.85)
  /// Setup progress dots for steps not reached yet.
  public static let progressTodo = Color(light: 0xD9DAE0, dark: 0x2A2B30)
  public static let notificationPreview = Color(
    light: 0xF0F0F4, dark: 0x28292E, lightOpacity: 0.72, darkOpacity: 0.72)
  /// The intro's lights: a low one under the board, and the one behind the mark with its ring.
  static let introAmbient = Color(light: 0x6E96DC, dark: 0x6E96DC, lightOpacity: 0.16, darkOpacity: 0.16)
  static let introGlow = Color(light: 0x6E96DC, dark: 0xE1E8F5, lightOpacity: 0.20, darkOpacity: 0.20)
  static let introRing = Color(light: 0x6E96DC, dark: 0xE1E8F5)
  /// Claude's brand clay, used only for its mark.
  public static let claudeMark = Color(light: 0xD97757, dark: 0xD97757)

  static let rowDivider = Color.neutralOverlay(0.04)
  static let timelineRule = Color.neutralOverlay(0.08)
  static let cardShadow = Color(light: 0x000000, dark: 0x000000, lightOpacity: 0.08, darkOpacity: 0.30)
  static let notificationShadow = Color(light: 0x000000, dark: 0x000000, lightOpacity: 0.18, darkOpacity: 0.70)

  static let primaryTop = Color(light: 0x27282F, dark: 0xF4F4F5)
  static let primaryHover = Color(light: 0x33343C, dark: 0xFFFFFF)
  static let primaryBottom = Color(light: 0x15161B, dark: 0xDADADD)
  static let primaryInk = Color(light: 0xF7F7F8, dark: 0x0B0C0E)
  static let primaryKeycapInk = Color(light: 0xC1C2CA, dark: 0x6E6F76)
  static let primaryBorder = Color.black.opacity(0.12)
  static let secondaryFill = Color.neutralOverlay(0.04)
  static let secondaryHover = Color.neutralOverlay(0.07)
  static let secondaryPressed = Color.neutralOverlay(0.02)
  static let secondaryBorder = Color.neutralOverlay(0.08)
  static let ghostHover = Color.neutralOverlay(0.06)
  static let ghostPressed = Color.neutralOverlay(0.04)
  static let keycapFill = Color.neutralOverlay(0.04)
  static let keycapBorder = Color.neutralOverlay(0.10)

  public enum Metric {
    public static let sidebarWidth: CGFloat = 232
    public static let toolbarHeight: CGFloat = 48
    public static let navRowHeight: CGFloat = 28
    public static let groupHeaderHeight: CGFloat = 32
    public static let attentionRowHeight: CGFloat = 40
    public static let listRowHeight: CGFloat = 44
    public static let listBranchWidth: CGFloat = 150
    public static let columnGap: CGFloat = 12
    public static let columnMinWidth: CGFloat = 200
    public static let swipeShadowWidth: CGFloat = 16
    /// Back and forward icons sit in square ghost buttons: this width plus the button's padding.
    public static let historyIconWidth: CGFloat = 8
    public static let cardPaddingH: CGFloat = 12
    public static let cardPaddingV: CGFloat = 10
    public static let cardGap: CGFloat = 8
    public static let cardStackGap: CGFloat = 6
    public static let cardRadius: CGFloat = 8
    public static let rowRadius: CGFloat = 6
    public static let buttonHeight: CGFloat = 28
    public static let rowButtonHeight: CGFloat = 24
    public static let buttonRadius: CGFloat = 6
    public static let keycapRadius: CGFloat = 4
    public static let popoverWidth: CGFloat = 376
    static let catchUpNoticeWidth: CGFloat = 320
    public static let popoverPadding: CGFloat = 6
    public static let popoverRowRadius: CGFloat = 10
    static let snoozePickerWidth: CGFloat = 464
    static let snoozeCalendarWidth: CGFloat = 210
    /// A day, a common time, and the time field.
    static let snoozeCellHeight: CGFloat = 28
    public static let avatarSize: CGFloat = 18
    public static let avatarMarkSize: CGFloat = 11
    public static let emptyTileSize: CGFloat = 36
    public static let emptyTileRadius: CGFloat = 9
    public static let emptyTextMaxWidth: CGFloat = 380
    /// 980 pt including the 48 pt side padding.
    public static let detailMainMaxWidth: CGFloat = 884
    /// A detail's buttons move below the title rather than leave it less than this.
    static let detailTitleMinWidth: CGFloat = 160
    /// The buttons of a suggested issue move below its text rather than leave it less than this.
    static let suggestionMinWidth: CGFloat = 260
    public static let detailPropertiesWidth: CGFloat = 300
    public static let windowDefault = CGSize(width: 1280, height: 800)
    public static let windowMinimum = CGSize(width: 960, height: 600)
    public static let setupColumnWidth: CGFloat = 560
    /// Steps start where a step this tall would be centered, so titles keep their place from step to step.
    static let setupStepHeight: CGFloat = 520
    static let setupStepMinTopInset: CGFloat = 24
    public static let setupButtonHeight: CGFloat = 32
    public static let setupFieldHeight: CGFloat = 36
    public static let setupFooterHeight: CGFloat = 64
    public static let settingsDefault = CGSize(width: 700, height: 600)
    static let settingsMinimum = CGSize(width: 620, height: 420)
    static let settingsSidebarWidth: CGFloat = 215
    static let shortcutFieldWidth: CGFloat = 96
    public static let paletteWidth: CGFloat = 640
    public static let paletteTopInset: CGFloat = 104
    public static let paletteRadius: CGFloat = 16
    public static let palettePadding: CGFloat = 6
    public static let paletteRowRadius = paletteRadius - palettePadding
    public static let paletteFieldHeight: CGFloat = 54
    public static let paletteHeaderHeight: CGFloat = 26
    public static let paletteSectionGap: CGFloat = 2
    public static let paletteTaskRowHeight: CGFloat = 38
    public static let paletteActionRowHeight: CGFloat = 36
    public static let paletteIDWidth: CGFloat = 48
    static let paletteIssueMaxWidth: CGFloat = 260
    public static let paletteFooterHeight: CGFloat = 38
    public static let paletteListMaxHeight =
      2 * palettePadding + 2 * paletteHeaderHeight + paletteSectionGap + 8.5 * paletteTaskRowHeight
    /// Higher than `paletteTopInset`, so the sheet with both global hotkeys fits the minimum window height.
    static let shortcutsTopInset: CGFloat = 80
    static let shortcutsBottomInset: CGFloat = 12
  }

  public enum Font {
    public static let detailTitle = SwiftUI.Font.system(size: 22, weight: .semibold)
    static let detailHeading = SwiftUI.Font.system(size: 12, weight: .medium)
    static let propertyMono = SwiftUI.Font.system(size: 11.5, design: .monospaced)
    public static let title = SwiftUI.Font.system(size: 13, weight: .medium)
    public static let heading = SwiftUI.Font.system(size: 13, weight: .semibold)
    public static let emptyTitle = SwiftUI.Font.system(size: 14, weight: .semibold)
    public static let emptyBody = SwiftUI.Font.system(size: 13)
    public static let body = SwiftUI.Font.system(size: 12.5)
    public static let meta = SwiftUI.Font.system(size: 12)
    public static let small = SwiftUI.Font.system(size: 11.5)
    public static let keycap = SwiftUI.Font.system(size: 11)
    public static let historyIcon = SwiftUI.Font.system(size: 12, weight: .semibold)
    public static let mono = SwiftUI.Font.system(size: 11, design: .monospaced)
    public static let command = SwiftUI.Font.system(size: 12, design: .monospaced)
    static let issueKey = SwiftUI.Font.system(size: 11.5, weight: .medium)
    static let issueStatus = SwiftUI.Font.system(size: 11, weight: .medium)
    public static let monoSmall = SwiftUI.Font.system(size: 10.5, design: .monospaced)
    public static let setupTitle = SwiftUI.Font.system(size: 24, weight: .semibold)
    public static let setupLead = SwiftUI.Font.system(size: 14)
    static let introTitle = SwiftUI.Font.system(size: 44, weight: .semibold)
    static let introTagline = SwiftUI.Font.system(size: 16)
    public static let setupName = SwiftUI.Font.system(size: 14, weight: .medium)
    public static let setupRow = SwiftUI.Font.system(size: 13.5)
    public static let setupBody = SwiftUI.Font.system(size: 13)
    public static let paletteQuery = SwiftUI.Font.system(size: 15)
    public static let paletteRow = SwiftUI.Font.system(size: 13.5)
    public static let paletteHeader = SwiftUI.Font.system(size: 11.5, weight: .medium)
  }

  public enum Motion {
    public static let hoverDuration: TimeInterval = 0.12
    public static let hover = Animation.easeOut(duration: hoverDuration)
    public static let disclosure = Animation.easeInOut(duration: 0.2)
    public static let halfPageScroll = Animation.easeOut(duration: 0.15)
    /// The palette grows from this scale as it fades in.
    public static let paletteScale: CGFloat = 0.97
    /// One working-glyph turn.
    public static let workingTurn: Double = 1.2
    /// One refresh-icon turn, and the shortest a shown spin lasts.
    public static let refreshTurn: Duration = .milliseconds(640)
    /// Waits shorter than this show no spinner.
    public static let loaderDelay: Duration = .milliseconds(300)
    /// Dims what a running attempt is about to replace, once it has taken as long as `loaderDelay`.
    static let stale = Animation.easeOut(duration: hoverDuration).delay(0.3)
    /// A check's disc grows a little past its edge and settles.
    static let checkFill = Animation.timingCurve(0.34, 1.56, 0.64, 1, duration: 0.36)
    static let checkDraw = Animation.timingCurve(0.65, 0, 0.35, 1, duration: 0.26)
    static let checkLeave = Animation.easeIn(duration: 0.14)
    public static let copiedFeedback: Duration = .milliseconds(1500)
  }

  static func selectionRingNeedsBacking(accent: Color.Resolved, on card: Color.Resolved) -> Bool {
    accent.contrastRatio(with: card) < 3
  }
}

private extension Color.Resolved {
  func contrastRatio(with other: Color.Resolved) -> Double {
    let (first, second) = (relativeLuminance, other.relativeLuminance)
    return (max(first, second) + 0.05) / (min(first, second) + 0.05)
  }

  var relativeLuminance: Double {
    0.2126 * Double(linearRed) + 0.7152 * Double(linearGreen) + 0.0722 * Double(linearBlue)
  }
}

private extension Color {
  init(light: UInt32, dark: UInt32, lightOpacity: Double = 1, darkOpacity: Double = 1) {
    let light = NSColor(sRGBHex: light, opacity: lightOpacity)
    let dark = NSColor(sRGBHex: dark, opacity: darkOpacity)
    self.init(nsColor: NSColor(name: nil) { appearance in
      appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? dark : light
    })
  }

  static func neutralOverlay(_ opacity: Double) -> Color {
    Color(light: 0x000000, dark: 0xFFFFFF, lightOpacity: opacity, darkOpacity: opacity)
  }
}

private extension NSColor {
  convenience init(sRGBHex hex: UInt32, opacity: Double) {
    self.init(
      srgbRed: Double((hex >> 16) & 0xFF) / 255,
      green: Double((hex >> 8) & 0xFF) / 255,
      blue: Double(hex & 0xFF) / 255,
      alpha: opacity
    )
  }
}
