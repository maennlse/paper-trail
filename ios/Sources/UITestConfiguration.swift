// SPDX-License-Identifier: GPL-3.0-or-later
import Foundation

enum UITestConfiguration {
    /// Never change animation behavior without an explicitly isolated test profile.
    static func reduceAnimations(environment: [String: String]) -> Bool {
        environment["PAPERTRAIL_TEST_REDUCE_ANIMATIONS"] == "1"
            && UUID(uuidString: environment["PAPERTRAIL_TEST_PROFILE"] ?? "") != nil
    }
}
