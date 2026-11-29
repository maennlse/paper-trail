// SPDX-License-Identifier: GPL-3.0-or-later
import SwiftUI
import UIKit

@main
struct PaperTrailApp: App {
    @StateObject private var model = LibraryModel()
    @Environment(\.scenePhase) private var scenePhase
    private let reduceTestAnimations: Bool

    init() {
        #if targetEnvironment(simulator)
        reduceTestAnimations = UITestConfiguration.reduceAnimations(
            environment: ProcessInfo.processInfo.environment)
        #else
        reduceTestAnimations = false
        #endif
        if reduceTestAnimations {
            UIView.setAnimationsEnabled(false)
        }
    }

    var body: some Scene {
        WindowGroup {
            NoteListView()
                .environmentObject(model)
                .preferredColorScheme(model.colorScheme)
                .environment(\.reducedTestAnimations, reduceTestAnimations)
                .transaction { transaction in
                    if reduceTestAnimations {
                        transaction.animation = nil
                        transaction.disablesAnimations = true
                    }
                }
                .task { await model.start() }
                .onChange(of: scenePhase) { _, phase in
                    if phase == .active {
                        Task { await model.refresh() }
                    } else {
                        model.flushForBackground()
                    }
                }
        }
    }
}
