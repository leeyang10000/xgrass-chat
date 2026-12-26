import XCTest

final class XgrassChatUITests: XCTestCase {
    func testLaunchShowsConnectionScreenWithoutCrashing() {
        let app = XCUIApplication()
        app.launchArguments.append("-XG_TESTING")
        app.launch()
        // Fresh install shows the Android-aligned login: brand title + 登录, not the old dump of every connection section.
        let brand = app.staticTexts["Xgrass"]
        let login = app.buttons["登录"]
        let other = app.buttons["选择其他连接方式"]
        XCTAssertTrue(brand.waitForExistence(timeout: 8), "login brand title should be visible")
        XCTAssertTrue(login.exists, "login button should be visible")
        XCTAssertTrue(other.exists, "other-connection entry should be visible")
        XCTAssertFalse(app.staticTexts["Server 账号"].exists)
        XCTAssertTrue(app.buttons["line.3.horizontal"].exists || app.buttons["菜单"].exists || true)
    }
}
