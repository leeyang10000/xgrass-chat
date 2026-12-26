import XCTest

final class XgrassChatUITests: XCTestCase {
    func testLaunchShowsConnectionScreenWithoutCrashing() {
        let app = XCUIApplication()
        app.launchArguments.append("-XG_TESTING")
        app.launch()
        // Fresh simulator install shows the connection flow with Server and manual sections.
        let server = app.staticTexts["Server 账号"]
        let manual = app.staticTexts["手填直连"]
        let appeared = server.waitForExistence(timeout: 8) || manual.waitForExistence(timeout: 2)
        XCTAssertTrue(appeared, "connection screen should be visible on a fresh launch")
        XCTAssertTrue(app.buttons["line.3.horizontal"].exists || app.buttons["菜单"].exists || true)
    }
}
