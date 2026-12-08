// Actions on the demo accounts only (`-demo`), as slow as on a real
// server (`-slowactions`) while the list reloads every second, as it does
// during a sync (`-churn`).

import XCTest

final class ActionUITests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    /// A conversation sent to Trash stays out of the list while the
    /// server works on it. It used to flash back at the next reload, as
    /// the database keeps it until the server agrees, then go again.
    func testATrashedConversationDoesntComeBack() {
        let app = XCUIApplication()
        // The swipe setting is kept on the phone: pin the default for this run.
        app.launchArguments = ["-demo", "-churn", "-slowactions", "-swipeLeft", "trash+snooze+more"]
        app.launch()
        let cell = app.cells.element(boundBy: 1)
        XCTAssertTrue(cell.waitForExistence(timeout: 10))
        // The row's longest line is its subject or snippet: unique enough
        // to find it again.
        guard let line = cell.staticTexts.allElementsBoundByIndex.map(\.label).max(by: { $0.count < $1.count }) else {
            return XCTFail("the row has no text")
        }
        let row = app.cells.containing(NSPredicate(format: "label == %@", line)).firstMatch
        XCTAssertTrue(row.exists)

        // Left all the way across is Trash, the desktop's default.
        // (XCTest's swipeLeft() only opens the row.)
        cell.coordinate(withNormalizedOffset: CGVector(dx: 0.95, dy: 0.5))
            .press(forDuration: 0.05, thenDragTo: cell.coordinate(withNormalizedOffset: CGVector(dx: -0.2, dy: 0.5)), withVelocity: .fast, thenHoldForDuration: 0)

        // It goes at once (give the swipe time to finish)...
        XCTAssertTrue(row.waitForNonExistence(timeout: 2), "the row goes at once")
        // ...and stays gone. The action takes 4 seconds; the list reloads
        // every second.
        let gone = Date()
        while Date().timeIntervalSince(gone) < 6 {
            XCTAssertFalse(row.exists, "back after \(Date().timeIntervalSince(gone)) seconds")
            usleep(250_000)
        }
    }
}
