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

    /// As the Linux application reads them, see `answer.rs`.
    enum Block: Equatable {
        /// A few words that are the whole answer: a time, a price, a name.
        case fact(String)
        case title(String)
        case point(mark: String, String)
        case text(String)
        /// The first row names the columns.
        case table([[String]])
        /// To be used as it is.
        case code(String)
        /// Beside the matter, such as where it is from.
        case aside(String)
    }

    /// A longer one is a sentence to read, and no longer something to see at a glance.
    private static let longestFact = 60

    /// The little Markdown that models write.
    var blocks: [Block] {
        let lines = text.components(separatedBy: .newlines)
        let trimmed = lines.map { $0.trimmingCharacters(in: .whitespaces) }
        var found: [Block] = []
        var next = 0
        while next < lines.count {
            let line = trimmed[next]
            next += 1
            if line.isEmpty { continue }
            let bare = line.drop { $0 == "#" }.trimmingCharacters(in: .whitespaces)
            if line.hasPrefix("```") {
                let end = trimmed[next...].firstIndex { $0.hasPrefix("```") } ?? lines.count
                if end > next { found.append(.code(lines[next..<end].joined(separator: "\n"))) }
                next = end + 1
            } else if let first = Self.cells(line) {
                var rows = [first]
                while next < lines.count, let row = Self.cells(trimmed[next]) {
                    rows.append(row)
                    next += 1
                }
                let table = Self.table(rows)
                found.append(table.isEmpty ? .text(line) : .table(table))
            } else if let point = Self.point(line) {
                found.append(point)
            } else if line.hasPrefix("#"), !bare.isEmpty {
                found.append(.title(bare))
            } else if let aside = Self.aside(line) {
                found.append(.aside(aside))
            } else if found.isEmpty, line.count <= 120, let below = trimmed[next...].first(where: { !$0.isEmpty }),
                      Self.point(below) != nil || Self.cells(below) != nil {
                // "The news of today:" is what the list below is called.
                found.append(.title(line.hasSuffix(":") ? String(line.dropLast()) : line))
            } else {
                found.append(.text(line))
            }
        }
        if found.count == 1, case .text(let only) = found[0], only.count <= Self.longestFact { return [.fact(only)] }
        return found
    }

    /// What goes to the clipboard: of a command only the command, without the marks around it.
    var toCopy: String {
        if blocks.count == 1, case .code(let code) = blocks[0] { code } else { text }
    }

    /// For whoever does not see it.
    var spoken: String {
        let plain = { (text: String) in text.replacingOccurrences(of: "**", with: "").replacingOccurrences(of: "`", with: "") }
        return blocks.map { block in
            switch block {
            case .fact(let text), .title(let text), .text(let text), .aside(let text), .point("•", let text): plain(text)
            case .point(let mark, let text): "\(mark). \(plain(text))"
            case .table(let rows): rows.map { plain($0.joined(separator: ", ")) }.joined(separator: ". ")
            case .code(let code): code
            }
        }
        .joined(separator: ".\n").replacingOccurrences(of: "..\n", with: ".\n")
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

    private static func cells(_ line: String) -> [String]? {
        guard line.hasPrefix("|") else { return nil }
        let row = line.dropFirst()
        return (row.hasSuffix("|") ? row.dropLast() : row).split(separator: "|", omittingEmptySubsequences: false)
            .map { $0.trimmingCharacters(in: .whitespaces) }
    }

    /// Without the line below the names, which says only that they are names, and with all rows of one length.
    private static func table(_ rows: [[String]]) -> [[String]] {
        let real = rows.filter { !$0.allSatisfy { $0.contains("--") && $0.allSatisfy(":- ".contains) } }
        let columns = real.map(\.count).max() ?? 0
        return real.map { $0 + Array(repeating: "", count: columns - $0.count) }
    }

    /// A line that is in italics as a whole.
    private static func aside(_ line: String) -> String? {
        for mark in ["_", "*"] where line.count > 2 && line.hasPrefix(mark) && line.hasSuffix(mark) {
            let inside = String(line.dropFirst().dropLast())
            if !inside.contains(mark) { return inside }
        }
        return nil
    }
}
