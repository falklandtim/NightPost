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
        // The Search button shows the field without always focusing it.
        field.tap()
        field.typeText("indexing")
        XCTAssertTrue(dinner.waitForNonExistence(timeout: 5), "the list didn't narrow without pressing Search")
        XCTAssertTrue(row(app, "roadmap").exists)
    }

    /// "kickoff" is in an old demo email that's only on the pretend
    /// server; and in Archive, so an Inbox-only search couldn't list it.
    /// It comes down and shows under "From the server".
    func testFindsOlderMailOnTheServer() {
        let app = XCUIApplication()
        app.launchArguments = ["-demo"]
        app.launch()
        XCTAssertTrue(row(app, "Dinner on Saturday").waitForExistence(timeout: 10))
        let button = app.buttons["Search"]
        if button.waitForExistence(timeout: 2) {
            button.tap()
        }
        let field = app.searchFields.firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        // The Search button shows the field without always focusing it.
        field.tap()
        field.typeText("kickoff")
        XCTAssertTrue(row(app, "Northwind kickoff notes").waitForExistence(timeout: 10), "the server's find wasn't listed")
        XCTAssertTrue(app.staticTexts["From the server"].exists)
    }

    /// A conversation in the list, by words in its subject. Each row is
    /// one button whose label has the subject and preview in it.
    private func row(_ app: XCUIApplication, _ words: String) -> XCUIElement {
        app.buttons.matching(NSPredicate(format: "label CONTAINS %@", words)).firstMatch
    }
}
