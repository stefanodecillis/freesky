import Foundation

/// What the owner wanted to know, written large on the desktop until it has been read, the owner closes
/// it, or goes on.
public struct DesktopText: Equatable, Sendable {
    public let text: String

    public init(_ text: String) {
        self.text = text
    }

    public var lasts: TimeInterval { Self.readingTime(text, notice: 30) }

    /// Long enough to notice a text and read it, in seconds.
    static func readingTime(_ text: String, notice: TimeInterval) -> TimeInterval {
        min(180, notice + 0.5 * Double(text.split(whereSeparator: \.isWhitespace).count))
    }

    enum Block: Equatable {
        case title(String)
        case point(mark: String, String)
        case text(String)
        /// Where the list above it is from.
        case source(String)
    }

    /// The little Markdown that models write without being asked.
    var blocks: [Block] {
        let lines = text.split(whereSeparator: \.isNewline)
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty }
        var found: [Block] = []
        for (index, line) in lines.enumerated() {
            let bare = line.drop { $0 == "#" }.trimmingCharacters(in: .whitespaces)
            if let point = Self.point(line) {
                found.append(point)
            } else if line.hasPrefix("#") {
                found.append(.title(bare))
            } else if index == 0, line.count <= 120, lines.count > 1, Self.point(lines[1]) != nil {
                // "The news of today:" is what the list below is called.
                found.append(.title(line.hasSuffix(":") ? String(line.dropLast()) : line))
            } else {
                found.append(.text(line))
            }
        }
        if found.count > 1, case .text(let last) = found[found.count - 1], case .point = found[found.count - 2] {
            found[found.count - 1] = .source(last)
        }
        return found
    }

    private static func point(_ line: String) -> Block? {
        if let mark = ["- ", "• ", "* "].first(where: line.hasPrefix) {
            return .point(mark: "•", line.dropFirst(mark.count).trimmingCharacters(in: .whitespaces))
        }
        let digits = line.prefix { $0.isASCII && $0.isNumber }
        let rest = line.dropFirst(digits.count)
        guard (1...2).contains(digits.count), rest.hasPrefix(". ") || rest.hasPrefix(") ") else { return nil }
        return .point(mark: String(digits), rest.dropFirst(2).trimmingCharacters(in: .whitespaces))
    }
}
