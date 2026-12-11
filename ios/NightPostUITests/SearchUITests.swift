// Searching on the demo accounts (`-demo`): the list narrows as you type,
// without pressing Search.

import XCTest

final class SearchUITests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    /// "indexing" is deep in the demo roadmap email's text; typing it
    /// (no Return) leaves that conversation and takes the others away.
    func testSearchesAsYouType() {
        let app = XCUIApplication()
        app.launchArguments = ["-demo"]
        app.launch()
        let dinner = row(app, "Dinner on Saturday")
        XCTAssertTrue(dinner.waitForExistence(timeout: 10))
        // iOS 26 puts search behind a button at the bottom.
        let button = app.buttons["Search"]
        if button.waitForExistence(timeout: 2) {
            button.tap()
        }
        let field = app.searchFields.firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.typeText("indexing")
        XCTAssertTrue(dinner.waitForNonExistence(timeout: 5), "the list didn't narrow without pressing Search")
        XCTAssertTrue(row(app, "roadmap").exists)
    }

    /// A conversation in the list, by words in its subject. Each row is
    /// one button whose label has the subject and preview in it.
    private func row(_ app: XCUIApplication, _ words: String) -> XCUIElement {
        app.buttons.matching(NSPredicate(format: "label CONTAINS %@", words)).firstMatch
    }
}
