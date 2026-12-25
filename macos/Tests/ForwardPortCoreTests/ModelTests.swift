import XCTest

@testable import ForwardPortCore

final class ModelTests: XCTestCase {
    func testIconsStayInsideTheirSquare() {
        for status in MenuBarStatus.allCases {
            XCTAssertFalse(status.icon.isEmpty)
            for line in status.icon {
                XCTAssertGreaterThan(line.points.count, 1)
                for point in line.points {
                    for value in [point.x, point.y] {
                        XCTAssertGreaterThanOrEqual(value - line.width / 2, 0, "\(status)")
                        XCTAssertLessThanOrEqual(
                            value + line.width / 2, IconLine.square, "\(status)")
                    }
                }
            }
        }
    }

    func testEveryIconStateHasItsOwnLabel() {
        XCTAssertEqual(
            Set(MenuBarStatus.allCases.map(\.label)).count, MenuBarStatus.allCases.count)
    }

    func testPlaceholderHeadingCountsItsRowsAndNamesAreUnique() throws {
        let list = HostList.placeholder
        let others = try XCTUnwrap(list.sections.last)
        XCTAssertEqual(others.title, "Other hosts (\(others.rows.count))")
        let names = list.sections.flatMap(\.rows).map(\.name)
        XCTAssertEqual(Set(names).count, names.count)
    }
}
