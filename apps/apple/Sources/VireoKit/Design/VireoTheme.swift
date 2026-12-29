import SwiftUI

/// Dark optical-instrument design tokens matching docs/design/m1-spec.md.
public enum VireoTheme {
    // Core surfaces
    public static let bgCanvas = Color(hex: 0x090B0E)
    public static let bgSurface = Color(hex: 0x14171D)
    public static let bgCard = Color(hex: 0x1B2028)
    public static let bgElevated = Color(hex: 0x202631)
    public static let bgHud = Color(red: 18.0 / 255.0, green: 22.0 / 255.0, blue: 28.0 / 255.0, opacity: 0.84)

    // Borders & text
    public static let borderSubtle = Color.white.opacity(0.09)
    public static let borderStrong = Color.white.opacity(0.16)
    public static let textPrimary = Color(hex: 0xF1F5F9)
    public static let textSecondary = Color(hex: 0x94A3B8)
    public static let textTertiary = Color(hex: 0x64748B)

    // Semantic accent & link path indicators
    public static let accent = Color(hex: 0x38BDF8)
    public static let accentHover = Color(hex: 0x7DD3FC)
    public static let stateDirect = Color(hex: 0x22C55E)   // LAN / P2P direct
    public static let stateRelay = Color(hex: 0xF59E0B)    // Relay <= 4.9 Mbps
    public static let stateDanger = Color(hex: 0xEF4444)   // Disconnected / error / active host dot

    // Typography
    public static func mono(_ size: CGFloat, weight: Font.Weight = .medium) -> Font {
        .system(size: size, weight: weight, design: .monospaced)
    }

    public static func heroCodeFont(size: CGFloat = 24) -> Font {
        .system(size: size, weight: .bold, design: .monospaced)
    }
}

public extension Color {
    init(hex: UInt32, alpha: Double = 1.0) {
        let r = Double((hex >> 16) & 0xFF) / 255.0
        let g = Double((hex >> 8) & 0xFF) / 255.0
        let b = Double(hex & 0xFF) / 255.0
        self.init(.sRGB, red: r, green: g, blue: b, opacity: alpha)
    }
}

/// Reusable dark optical card container.
public struct VireoCardModifier: ViewModifier {
    var padding: CGFloat = 16
    var cornerRadius: CGFloat = 12

    public func body(content: Content) -> some View {
        content
            .padding(padding)
            .background(
                RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                    .fill(VireoTheme.bgCard)
            )
            .overlay(
                RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                    .strokeBorder(VireoTheme.borderSubtle, lineWidth: 1)
            )
    }
}

public extension View {
    func vireoCard(padding: CGFloat = 16, cornerRadius: CGFloat = 12) -> some View {
        modifier(VireoCardModifier(padding: padding, cornerRadius: cornerRadius))
    }

    func vireoTabularMono(_ size: CGFloat = 12, weight: Font.Weight = .medium) -> some View {
        self
            .font(VireoTheme.mono(size, weight: weight))
            .monospacedDigit()
    }
}

/// Primary sky-accent pill/rounded action button.
public struct VireoPrimaryButtonStyle: ButtonStyle {
    var isDisabled: Bool = false

    public init(isDisabled: Bool = false) {
        self.isDisabled = isDisabled
    }

    public func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.system(size: 14, weight: .semibold))
            .foregroundStyle(VireoTheme.bgCanvas)
            .padding(.horizontal, 18)
            .padding(.vertical, 10)
            .background(
                RoundedRectangle(cornerRadius: 9, style: .continuous)
                    .fill(
                        isDisabled
                            ? VireoTheme.accent.opacity(0.35)
                            : (configuration.isPressed ? VireoTheme.accentHover : VireoTheme.accent)
                    )
            )
            .scaleEffect(configuration.isPressed ? 0.985 : 1.0)
            .animation(.easeOut(duration: 0.12), value: configuration.isPressed)
    }
}

/// Danger red button (immediate disconnect).
public struct VireoDangerButtonStyle: ButtonStyle {
    public init() {}

    public func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.system(size: 13, weight: .semibold))
            .foregroundStyle(.white)
            .padding(.horizontal, 14)
            .padding(.vertical, 8)
            .background(
                RoundedRectangle(cornerRadius: 8, style: .continuous)
                    .fill(VireoTheme.stateDanger.opacity(configuration.isPressed ? 0.78 : 1.0))
            )
    }
}

/// Subtle glass button for HUD and secondary controls.
public struct VireoSubtleButtonStyle: ButtonStyle {
    var active: Bool = false

    public init(active: Bool = false) {
        self.active = active
    }

    public func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.system(size: 12, weight: .medium))
            .foregroundStyle(active ? VireoTheme.accent : VireoTheme.textPrimary)
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .background(
                RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .fill(
                        active
                            ? VireoTheme.accent.opacity(0.16)
                            : Color.white.opacity(configuration.isPressed ? 0.14 : 0.07)
                    )
            )
            .overlay(
                RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .strokeBorder(
                        active ? VireoTheme.accent.opacity(0.45) : VireoTheme.borderSubtle,
                        lineWidth: 1
                    )
            )
    }
}
