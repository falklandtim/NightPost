// Reading a conversation, on the demo accounts only (`-demo`): newest
// email first, as on the desktop, and earlier messages quoted under a
// reply folded behind "•••", in HTML and in plain text; in dark mode,
// emails recoloured to match.

import XCTest

final class ThreadUITests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    /// Open the demo's dinner conversation: Maya's question, Alex's
    /// plain-text answer quoting it, and Maya's Gmail reply quoting both.
    private func openDinner() -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-demo"]
        app.launch()
        let row = app.cells.containing(NSPredicate(format: "label CONTAINS 'Dinner'")).firstMatch
        XCTAssertTrue(row.waitForExistence(timeout: 10))
        row.tap()
        return app
    }

    private func keep(_ app: XCUIApplication, _ name: String) {
        let shot = XCTAttachment(screenshot: app.screenshot())
        shot.name = name
        shot.lifetime = .keepAlways
        add(shot)
    }

    /// The newest email is at the top, open, with only what Maya wrote:
    /// the quote opens with "•••" and closes again, the card growing and
    /// shrinking to fit.
    func testNewestFirstWithItsQuoteFolded() {
        let app = openDinner()
        let web = app.webViews.firstMatch
        let newest = web.staticTexts.containing(NSPredicate(format: "label CONTAINS 'Already done'")).firstMatch
        XCTAssertTrue(newest.waitForExistence(timeout: 10), "Maya's reply shows")
        let alex = app.staticTexts["Alex Rivera"]
        XCTAssertTrue(alex.exists)
        XCTAssertLessThan(newest.frame.minY, alex.frame.minY, "newest first")

        let quoted = web.staticTexts.containing(NSPredicate(format: "label CONTAINS 'Should I book'")).firstMatch
        XCTAssertFalse(quoted.exists, "the quote starts folded")
        keep(app, "thread-folded")
        let folded = web.frame.height

        let dots = web.buttons["Show quoted text"].exists ? web.buttons["Show quoted text"] : web.staticTexts["•••"]
        XCTAssertTrue(dots.exists, "there's a ••• to open it")
        dots.tap()
        XCTAssertTrue(quoted.waitForExistence(timeout: 5), "••• shows the quote")
        XCTAssertTrue(wait(until: { web.frame.height > folded + 40 }), "the card grows to fit")
        keep(app, "thread-unfolded")

        dots.tap()
        XCTAssertTrue(wait(until: { abs(web.frame.height - folded) < 4 }), "and shrinks back: \(web.frame.height) vs \(folded)")
    }

    /// Alex's plain-text answer shows his words, with Maya's question
    /// behind "•••".
    func testPlainTextQuoteFolds() {
        let app = openDinner()
        let alex = app.staticTexts["Alex Rivera"]
        XCTAssertTrue(alex.waitForExistence(timeout: 10))
        alex.tap()
        let question = app.staticTexts.containing(NSPredicate(format: "label CONTAINS 'Basque place'")).firstMatch
        let dots = app.buttons["Show quoted text"].firstMatch
        XCTAssertTrue(dots.waitForExistence(timeout: 5), "Alex's quote is folded")
        XCTAssertFalse(question.exists, "Maya's question is hidden in Alex's answer")
        dots.tap()
        XCTAssertTrue(question.waitForExistence(timeout: 5), "••• shows it")
        keep(app, "thread-plain-unfolded")
    }

    /// A wide newsletter, scaled to the card, shows down to its footer:
    /// the card is sized to where the email ends, not cut short.
    func testAWideEmailShowsWhole() {
        let app = XCUIApplication()
        app.launchArguments = ["-demo"]
        app.launch()
        XCTAssertTrue(app.cells.firstMatch.waitForExistence(timeout: 10))
        // It's further down the list than the screen shows.
        let row = app.cells.containing(NSPredicate(format: "label CONTAINS 'November roast'")).firstMatch
        for _ in 0..<5 where !row.isHittable { app.swipeUp() }
        XCTAssertTrue(row.isHittable, "the newsletter is in the list")
        row.tap()
        let web = app.webViews.firstMatch
        let footer = web.links["Unsubscribe"]
        XCTAssertTrue(footer.waitForExistence(timeout: 10))
        XCTAssertTrue(wait(until: { footer.frame.maxY <= web.frame.maxY + 1 && footer.frame.minY > web.frame.minY }), "the footer is inside the card: \(footer.frame) in \(web.frame)")
        keep(app, "thread-newsletter")
    }

    /// In dark mode a white newsletter turns dark, with light text, as on
    /// the desktop; with "Match emails to dark mode" off it stays on white
    /// paper.
    func testDarkModeRecoloursEmails() {
        for (darkEmails, expectDark) in [("1", true), ("0", false)] {
            let app = XCUIApplication()
            app.launchArguments = ["-demo", "-appearance", "dark", "-darkEmails", darkEmails]
            app.launch()
            XCTAssertTrue(app.cells.firstMatch.waitForExistence(timeout: 10))
            let row = app.cells.containing(NSPredicate(format: "label CONTAINS 'November roast'")).firstMatch
            for _ in 0..<5 where !row.isHittable { app.swipeUp() }
            row.tap()
            let web = app.webViews.firstMatch
            XCTAssertTrue(web.links["Unsubscribe"].waitForExistence(timeout: 10))
            // Give the recolouring a moment after the page loads.
            RunLoop.current.run(until: Date().addingTimeInterval(1))
            let shot = app.screenshot()
            keep(app, expectDark ? "thread-dark-email" : "thread-dark-paper")
            let dark = darkShare(shot.image, in: web.frame)
            if expectDark {
                XCTAssertGreaterThan(dark, 0.7, "the email is dark: \(dark)")
            } else {
                XCTAssertLessThan(dark, 0.3, "the email is on white paper: \(dark)")
            }
            app.terminate()
        }
    }

    /// How much of `frame` (in points) is dark in `image`, from a grid of
    /// samples.
    private func darkShare(_ image: UIImage, in frame: CGRect) -> Double {
        guard let cg = image.cgImage else { return 0 }
        let scale = CGFloat(cg.width) / image.size.width
        let w = cg.width, h = cg.height
        var pixels = [UInt8](repeating: 0, count: w * h * 4)
        let ctx = CGContext(data: &pixels, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        ctx?.draw(cg, in: CGRect(x: 0, y: 0, width: w, height: h))
        let visible = frame.intersection(CGRect(origin: .zero, size: image.size))
        var dark = 0, all = 0
        for i in 1..<20 {
            for j in 1..<20 {
                let x = Int((visible.minX + visible.width * CGFloat(i) / 20) * scale)
                let y = Int((visible.minY + visible.height * CGFloat(j) / 20) * scale)
                guard x >= 0, x < w, y >= 0, y < h else { continue }
                let o = (y * w + x) * 4
                let luma = 0.2126 * Double(pixels[o]) + 0.7152 * Double(pixels[o + 1]) + 0.0722 * Double(pixels[o + 2])
                all += 1
                if luma < 90 { dark += 1 }
            }
        }
        return all == 0 ? 0 : Double(dark) / Double(all)
    }

    private func wait(until done: () -> Bool, timeout: TimeInterval = 5) -> Bool {
        let end = Date().addingTimeInterval(timeout)
        while Date() < end {
            if done() { return true }
            RunLoop.current.run(until: Date().addingTimeInterval(0.2))
        }
        return done()
    }
}
