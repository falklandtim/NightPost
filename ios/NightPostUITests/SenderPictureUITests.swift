// Sender pictures in the list's circles, on the demo accounts. Demo
// addresses never get a real logo (and the tests never touch the network),
// so `-demologos` gives every sender a solid orange picture: the circle
// shows it in place of the initials, or not when the setting is off.

import XCTest

final class SenderPictureUITests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    func testListShowsSenderPictures() {
        XCTAssertTrue(avatarRow(["-demologos"]).contains(where: isOrange), "the circle shows the sender's picture")
    }

    func testSettingTurnsSenderPicturesOff() {
        let row = avatarRow(["-demologos", "-senderPictures", "0"])
        XCTAssertFalse(row.isEmpty)
        XCTAssertFalse(row.contains(where: isOrange), "the letter instead")
    }

    /// The pixels across a demo sender's row, from the cell's edge to their
    /// name: the circle is there, beside the name's first line.
    private func avatarRow(_ args: [String]) -> [[Double]] {
        let app = XCUIApplication()
        app.launchArguments = ["-demo"] + args
        app.launch()
        let people = ["Alex Rivera", "Maya Chen", "Jordan Blake", "Priya Natarajan", "Sam Okafor"]
        let name = app.cells.staticTexts.matching(NSPredicate(format: "label IN %@", people)).firstMatch
        XCTAssertTrue(name.waitForExistence(timeout: 10))
        sleep(2)
        let shot = XCUIScreen.main.screenshot()
        let a = XCTAttachment(screenshot: shot)
        a.name = "sender-pictures \(args.joined(separator: " "))"
        a.lifetime = .keepAlways
        add(a)
        let y = name.frame.minY + 10
        return stride(from: 2.0, to: name.frame.minX, by: 2).compactMap { pixel(shot.image, at: CGPoint(x: $0, y: y)) }
    }

    private func isOrange(_ c: [Double]) -> Bool {
        c.count == 3 && c[0] > 220 && (100...160).contains(c[1]) && c[2] < 50
    }

    private func pixel(_ image: UIImage, at point: CGPoint) -> [Double]? {
        guard let cg = image.cgImage else { return nil }
        let scale = CGFloat(cg.width) / image.size.width
        let x = Int(point.x * scale), y = Int(point.y * scale)
        guard x >= 0, x < cg.width, y >= 0, y < cg.height else { return nil }
        var px = [UInt8](repeating: 0, count: 4)
        let ctx = CGContext(data: &px, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        ctx?.draw(cg, in: CGRect(x: -x, y: y - cg.height + 1, width: cg.width, height: cg.height))
        return [Double(px[0]), Double(px[1]), Double(px[2])]
    }
}
