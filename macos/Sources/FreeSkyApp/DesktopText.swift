import Foundation

/// An answer or a question, written large on the desktop until it has been read, the owner closes it,
/// or goes on.
public struct DesktopText: Equatable, Sendable {
    public enum Kind: Sendable {
        /// What the owner wanted to know.
        case answer
        /// What the agent wants to know.
        case question
        /// What the owner would not expect and cannot see.
        case notice
    }

    public let kind: Kind
    public let text: String

    public init(kind: Kind, text: String) {
        self.kind = kind
        self.text = text
    }

    /// Long enough to notice and read it, in seconds. A question waits for its answer.
    public var lasts: TimeInterval? {
        let reading = 0.5 * Double(text.split(whereSeparator: \.isWhitespace).count)
        return switch kind {
        case .answer: min(180, 30 + reading)
        case .notice: 10 + reading
        case .question: nil
        }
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
