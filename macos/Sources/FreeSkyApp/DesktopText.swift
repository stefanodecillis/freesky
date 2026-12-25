import Foundation

/// What FreeSky has to say, written large on the desktop.
public struct DesktopText: Equatable, Sendable {
    public enum Kind: Sendable {
        /// What the owner wanted to know. Stays until they close it or ask for something else.
        case answer
        /// The agent waits for a word from the owner.
        case question
        /// How it went. Goes away by itself.
        case note
    }

    public let kind: Kind
    public let text: String

    public init(kind: Kind, text: String) {
        self.kind = kind
        self.text = text
    }

    /// As long as it takes to notice and read it.
    public var lasts: TimeInterval? {
        kind == .note ? min(14, max(5, 3 + 0.06 * Double(text.count))) : nil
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
