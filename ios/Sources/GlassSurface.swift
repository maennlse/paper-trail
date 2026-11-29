// SPDX-License-Identifier: GPL-3.0-or-later
import SwiftUI

private struct ReducedTestAnimationsKey: EnvironmentKey {
    static let defaultValue = false
}

extension EnvironmentValues {
    var reducedTestAnimations: Bool {
        get { self[ReducedTestAnimationsKey.self] }
        set { self[ReducedTestAnimationsKey.self] = newValue }
    }
}

/// Glass belongs to the control layer, never the note's reading/editing surface.
private struct GlassSurface: ViewModifier {
    let radius: CGFloat
    let interactive: Bool
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.reducedTestAnimations) private var reducedTestAnimations
    @Environment(\.colorSchemeContrast) private var contrast

    @ViewBuilder
    func body(content: Content) -> some View {
        if reduceTransparency || contrast == .increased {
            content.background(Color(uiColor: .secondarySystemBackground),
                               in: RoundedRectangle(cornerRadius: radius))
                .overlay {
                    RoundedRectangle(cornerRadius: radius).stroke(.secondary, lineWidth: 1)
                        .allowsHitTesting(false)
                }
        } else {
            content.glassEffect(interactive && !reduceMotion && !reducedTestAnimations
                               ? .regular.interactive() : .regular,
                                in: RoundedRectangle(cornerRadius: radius))
        }
    }
}

extension View {
    func controlGlass(radius: CGFloat = 28, interactive: Bool = false) -> some View {
        modifier(GlassSurface(radius: radius, interactive: interactive))
    }

    /// Let the OS supply sheet materials, dimming, and toolbar glass.
    func nativeSheet() -> some View {
        presentationDragIndicator(.visible)
            .presentationCornerRadius(32)
    }
}
