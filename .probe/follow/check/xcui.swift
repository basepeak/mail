// Stand-ins for the parts of Apple's interface tests that the tests here use, so that Linux can check their types.
import UIKit
import XCTest

struct XCUIGestureVelocity: ExpressibleByIntegerLiteral, ExpressibleByFloatLiteral {
    init(integerLiteral value: Int) {}
    init(floatLiteral value: Double) {}
    static let `default`: XCUIGestureVelocity = 1, slow: XCUIGestureVelocity = 1, fast: XCUIGestureVelocity = 1
}
class XCUICoordinate {
    func withOffset(_ offset: CGVector) -> XCUICoordinate { self }
    func tap() {}
    func doubleTap() {}
    func press(forDuration: TimeInterval) {}
    func press(forDuration: TimeInterval, thenDragTo: XCUICoordinate) {}
    func press(forDuration: TimeInterval, thenDragTo: XCUICoordinate, withVelocity: XCUIGestureVelocity, thenHoldForDuration: TimeInterval) {}
}
class XCUIElement {
    struct KeyModifierFlags: OptionSet { let rawValue: UInt }
    var exists = true, isEnabled = true, isHittable = true, isSelected = false, label = "", identifier = "", frame = CGRect.zero
    let buttons = XCUIElementQuery(), keys = XCUIElementQuery(), keyboards = XCUIElementQuery(), menuItems = XCUIElementQuery(), alerts = XCUIElementQuery()
    let statusBars = XCUIElementQuery(), collectionViews = XCUIElementQuery(), staticTexts = XCUIElementQuery()
    var firstMatch: XCUIElement { self }
    func tap() {}
    func swipeUp(velocity: XCUIGestureVelocity) {}
    func typeKey(_ key: String, modifierFlags: KeyModifierFlags) {}
    func waitForExistence(timeout: TimeInterval) -> Bool { true }
    func coordinate(withNormalizedOffset: CGVector) -> XCUICoordinate { fatalError() }
}
class XCUIElementQuery {
    subscript(_ name: String) -> XCUIElement { fatalError() }
    var firstMatch: XCUIElement { fatalError() }
    var buttons: XCUIElementQuery { fatalError() }
    func matching(_ predicate: NSPredicate) -> XCUIElementQuery { self }
    func element(boundBy: Int) -> XCUIElement { fatalError() }
    var allElementsBoundByIndex: [XCUIElement] { fatalError() }
}
class XCUIApplication: XCUIElement {
    override init() {}
    init(bundleIdentifier: String) {}
    func launch() {}
    func terminate() {}
    var launchEnvironment: [String: String] = [:]
}
class XCUIScreenshot { var pngRepresentation = Data(), image = UIImage() }
class XCUIScreen {
    static var main: XCUIScreen { fatalError() }
    func screenshot() -> XCUIScreenshot { fatalError() }
}
enum UIDeviceOrientation: Int { case portrait, landscapeLeft, landscapeRight }
class XCUIDevice { static let shared = XCUIDevice(); var orientation = UIDeviceOrientation.portrait }
class NSPredicate { init(format: String, _ arguments: Any...) {} }
