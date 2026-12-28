import Charts
import FreeSkyKit
import SwiftUI

/// The minutes as they lie in the chart: the latest at the right edge, and room for a whole hour.
struct LastHour: Equatable {
    enum Line: CaseIterable, Hashable {
        /// The first is drawn below the others.
        case windowServer
        case freesky
    }

    struct Point: Equatable, Identifiable {
        /// From the left.
        let place: Int
        let percent: Double
        /// Grows with every gap. A line is not drawn across one.
        let run: Int
        var id: Int { place }
    }

    static let length = 60
    private let minutes: [Minute]

    init(_ minutes: [Minute]) {
        self.minutes = minutes.suffix(Self.length)
    }

    var isEmpty: Bool { minutes.isEmpty }

    func percent(of line: Line, at place: Int) -> Double? {
        let index = place - (Self.length - minutes.count)
        guard minutes.indices.contains(index) else { return nil }
        let share = line == .freesky ? minutes[index].freesky : minutes[index].windowServer
        return share.map { Double($0) * 100 }
    }

    func points(of line: Line) -> [Point] {
        var points: [Point] = []
        for place in 0..<Self.length {
            guard let percent = percent(of: line, at: place) else { continue }
            let run = points.last.map { $0.place == place - 1 ? $0.run : $0.run + 1 } ?? 0
            points.append(Point(place: place, percent: percent, run: run))
        }
        return points
    }

    /// A minute without neighbours, of which a line would show nothing.
    static func alone(in points: [Point]) -> [Point] {
        let runs = Dictionary(grouping: points, by: \.run)
        return points.filter { runs[$0.run]?.count == 1 }
    }

    /// The upper end of the scale, which has a round number in the middle as well.
    var top: Double {
        let most = Line.allCases.flatMap(points).map(\.percent).max() ?? 0
        return [10, 20, 40, 60, 80, 100, 200, 400].first { most <= $0 } ?? (most / 400).rounded(.up) * 400
    }

    /// The minute that lies nearest, if there is one.
    func place(near x: Double) -> Int? {
        let place = min(max(Int(x.rounded()), 0), Self.length - 1)
        return Line.allCases.contains { percent(of: $0, at: place) != nil } ? place : nil
    }
}

/// What FreeSky and the window server took, minute by minute.
struct LastHourChart: View {
    let hour: LastHour
    /// What the pointer is on.
    @State var place: Int?
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            legend
            chart
                .frame(height: 120)
                .accessibilityLabel(Strings.Diagnostics.lastHour)
        }
    }

    /// Says the values of a minute, too, so that nothing has to lie on top of the lines.
    private var legend: some View {
        HStack(spacing: 16) {
            ForEach([LastHour.Line.freesky, .windowServer], id: \.self) { line in
                HStack(spacing: 6) {
                    Capsule().fill(colour(line)).frame(width: 14, height: 3)
                    Text(name(line)).foregroundStyle(.explanation)
                    if let place {
                        Text(hour.percent(of: line, at: place).map(Strings.Diagnostics.percent) ?? "").monospacedDigit()
                    }
                }
            }
            Spacer(minLength: 0)
            if let place {
                Text(Strings.Diagnostics.minute(endedAgo: LastHour.length - 1 - place)).foregroundStyle(.explanation)
            }
        }
        .font(.callout)
        .lineLimit(1)
    }

    private var chart: some View {
        Chart {
            if let place {
                RuleMark(x: .value(Strings.Diagnostics.lastHour, place))
                    .foregroundStyle(Color.secondary.opacity(0.5))
                    .lineStyle(StrokeStyle(lineWidth: 1))
            }
            ForEach(LastHour.Line.allCases, id: \.self) { line in
                let points = hour.points(of: line)
                ForEach(points) { point in
                    LineMark(
                        x: .value(Strings.Diagnostics.lastHour, point.place),
                        y: .value(name(line), point.percent),
                        series: .value(name(line), "\(line) \(point.run)")
                    )
                }
                .foregroundStyle(colour(line))
                .lineStyle(StrokeStyle(lineWidth: 2, lineCap: .round, lineJoin: .round))
                ForEach(LastHour.alone(in: points) + points.filter { $0.place == place }) { point in
                    PointMark(x: .value(Strings.Diagnostics.lastHour, point.place), y: .value(name(line), point.percent))
                }
                .foregroundStyle(colour(line))
                .symbolSize(36)
            }
        }
        .chartLegend(.hidden)
        .chartXScale(domain: 0...LastHour.length - 1)
        .chartYScale(domain: 0...hour.top)
        .chartXAxis {
            AxisMarks(values: [0, LastHour.length - 1]) { mark in
                AxisValueLabel(anchor: mark.index == 0 ? .topLeading : .topTrailing, horizontalSpacing: 0) {
                    Text(mark.index == 0 ? Strings.Diagnostics.hourAgo : Strings.Diagnostics.present)
                }
            }
        }
        .chartYAxis {
            AxisMarks(position: .trailing, values: [0, hour.top / 2, hour.top]) { mark in
                AxisGridLine()
                AxisValueLabel { Text("\(Int(mark.as(Double.self) ?? 0))\u{A0}%") }
            }
        }
        .chartOverlay { chart in
            GeometryReader { space in
                Rectangle().fill(.clear).contentShape(Rectangle())
                    .onContinuousHover { hover in
                        guard case .active(let pointer) = hover, let plot = chart.plotFrame else { return place = nil }
                        place = chart.value(atX: pointer.x - space[plot].minX, as: Double.self).flatMap(hour.place(near:))
                    }
            }
        }
    }

    private func name(_ line: LastHour.Line) -> String {
        Strings.Diagnostics.name(line == .freesky ? .freesky : .windowServer)
    }

    /// Told apart also by those who do not see red or green, and clear enough on both backgrounds.
    private func colour(_ line: LastHour.Line) -> Color {
        switch (line, colorScheme == .dark) {
        case (.freesky, false): Color(hex: 0x2A78D6)
        case (.freesky, true): Color(hex: 0x3987E5)
        case (.windowServer, false): Color(hex: 0xEB6834)
        case (.windowServer, true): Color(hex: 0xD95926)
        }
    }
}
