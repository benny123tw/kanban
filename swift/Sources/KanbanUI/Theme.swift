import SwiftUI

public enum Theme {

  public static let sidebar = Color(hex: 0x0B0C0E)
  public static let window = Color(hex: 0x0F1012)
  public static let card = Color(hex: 0x141518)
  public static let cardHover = Color(hex: 0x18191D)
  public static let rowHover = Color.white.opacity(0.05)
  public static let rowSelected = Color.white.opacity(0.07)
  public static let popoverRowHover = Color.white.opacity(0.08)
  public static let groupBand = Color.white.opacity(0.025)
  public static let hairline = Color.white.opacity(0.06)
  public static let hairlineHighContrast = Color.white.opacity(0.12)
  public static let cardBorder = Color.white.opacity(0.07)
  public static let cardBorderStrong = Color.white.opacity(0.13)
  public static let cardBorderSelected = Color.white.opacity(0.20)
  public static let field = Color.white.opacity(0.04)
  public static let tile = Color(hex: 0x17181B)
  public static let markTile = Color(hex: 0x1F2024)
  public static let tileBorder = Color.white.opacity(0.08)
  /// The task detail's properties column.
  public static let properties = Color(hex: 0x0D0E10)
  /// Shades the page a swipe reveals, until it is fully uncovered.
  public static let swipeShade = Color.black.opacity(0.28)
  /// Shadow on the leading edge of the page a swipe moves over the other.
  public static let swipeShadow = Color.black.opacity(0.35)

  public static let ink = Color(hex: 0xEDEDEF)
  public static let inkBody = Color(hex: 0xD6D6DA)
  public static let inkNav = Color(hex: 0xB4B5BB)
  public static let inkSecondary = Color(hex: 0xA0A1A8)
  public static let inkTertiary = Color(hex: 0x808189)
  public static let avatar = Color(hex: 0x26272C)
  public static let avatarInk = Color(hex: 0xC8C9CE)

  public static let needsYou = Color(hex: 0xF2994A)
  public static let blocked = Color(hex: 0xEB5757)
  public static let blockedText = Color(hex: 0xF08C84)
  public static let working = Color(hex: 0x4EA7FC)
  public static let waiting = Color(hex: 0x808189)
  public static let done = Color(hex: 0x5C5D63)

  /// Setup guide: an agent card that is picked or hovered, and its picked outline.
  public static let pickSelected = Color(hex: 0x17181C)
  public static let pickBorderSelected = Color.white.opacity(0.34)
  /// A card a dragged session would land on.
  public static let dropTarget = working.opacity(0.85)
  /// Setup progress dots for steps not reached yet.
  public static let progressTodo = Color(hex: 0x2A2B30)
  public static let notificationPreview = Color(red: 40 / 255, green: 41 / 255, blue: 46 / 255).opacity(0.72)
  /// Claude's brand clay, used only for its mark.
  public static let claudeMark = Color(hex: 0xD97757)

  static let primaryTop = Color(hex: 0xF4F4F5)
  static let primaryBottom = Color(hex: 0xDADADD)
  static let primaryInk = Color(hex: 0x0B0C0E)
  static let primaryKeycapInk = Color(hex: 0x6E6F76)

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
    public static let popoverPadding: CGFloat = 6
    public static let popoverRowRadius: CGFloat = 10
    public static let avatarSize: CGFloat = 18
    public static let avatarMarkSize: CGFloat = 11
    public static let emptyTileSize: CGFloat = 36
    public static let emptyTileRadius: CGFloat = 9
    public static let emptyTextMaxWidth: CGFloat = 380
    /// 980 pt including the 48 pt side padding.
    public static let detailMainMaxWidth: CGFloat = 884
    public static let detailPropertiesWidth: CGFloat = 300
    public static let windowDefault = CGSize(width: 1280, height: 800)
    public static let windowMinimum = CGSize(width: 960, height: 600)
    public static let setupColumnWidth: CGFloat = 560
    public static let setupButtonHeight: CGFloat = 32
    public static let setupFieldHeight: CGFloat = 36
    public static let setupFooterHeight: CGFloat = 64
    public static let settingsWidth: CGFloat = 640
    public static let paletteWidth: CGFloat = 560
    public static let paletteTopInset: CGFloat = 80
    public static let paletteRadius: CGFloat = 12
    /// Rows keep `rowRadius`, which is `paletteRadius` minus this padding.
    public static let palettePadding: CGFloat = 6
    public static let paletteFieldHeight: CGFloat = 44
    public static let paletteRowHeight: CGFloat = 32
  }

  public enum Font {
    public static let detailTitle = SwiftUI.Font.system(size: 22, weight: .semibold)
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
    public static let monoSmall = SwiftUI.Font.system(size: 10.5, design: .monospaced)
    public static let setupTitle = SwiftUI.Font.system(size: 24, weight: .semibold)
    public static let setupLead = SwiftUI.Font.system(size: 14)
    public static let setupName = SwiftUI.Font.system(size: 14, weight: .medium)
    public static let setupRow = SwiftUI.Font.system(size: 13.5)
    public static let setupBody = SwiftUI.Font.system(size: 13)
    public static let paletteQuery = SwiftUI.Font.system(size: 15)
  }

  public enum Motion {
    public static let hover = Animation.easeOut(duration: 0.12)
    public static let disclosure = Animation.easeInOut(duration: 0.2)
    /// The palette grows from this scale as it fades in.
    public static let paletteScale: CGFloat = 0.97
    /// One working-glyph turn.
    public static let workingTurn: Double = 1.2
    /// One refresh-icon turn, and the shortest a shown spin lasts.
    public static let refreshTurn: Duration = .milliseconds(640)
    /// Waits shorter than this show no spinner.
    public static let loaderDelay: Duration = .milliseconds(300)
    public static let copiedFeedback: Duration = .milliseconds(1500)
  }
}

extension Color {
  init(hex: UInt32) {
    self.init(
      .sRGB,
      red: Double((hex >> 16) & 0xFF) / 255,
      green: Double((hex >> 8) & 0xFF) / 255,
      blue: Double(hex & 0xFF) / 255
    )
  }
}
