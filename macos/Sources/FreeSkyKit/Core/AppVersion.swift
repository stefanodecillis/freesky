import Foundation

/// What a build is called in usage data: "0.1.0", or "0.1.0+20261228" with the day on which it was built. The
/// day is enough to tell which build has a fault, and says less than the second does.
public enum AppVersion {
    /// Build numbers are the seconds since 1970, if whoever builds it gives them. This is September 2020.
    private static let firstTime: TimeInterval = 1_600_000_000

    public static func name(short: String?, build: String?) -> String? {
        guard let short, !short.isEmpty else { return nil }
        guard let build, let seconds = TimeInterval(build), seconds >= firstTime else { return short }
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "UTC") ?? calendar.timeZone
        let day = calendar.dateComponents([.year, .month, .day], from: Date(timeIntervalSince1970: seconds))
        return short + String(format: "+%04d%02d%02d", day.year ?? 0, day.month ?? 0, day.day ?? 0)
    }

    /// "0.1.0", for the user.
    public static var short: String? { Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String }

    /// For usage data. Nil for every build that is not one of FreeSky's makers for everybody: what somebody tries out
    /// with their own says nothing about it, and then no usage data is sent.
    public static func told(
        isRelease: Bool = isRelease, isForThePublic: Bool = BuildSignature.isForThePublic,
        info: [String: Any]? = Bundle.main.infoDictionary
    ) -> String? {
        guard isRelease, isForThePublic else { return nil }
        return name(short: info?["CFBundleShortVersionString"] as? String, build: info?["CFBundleVersion"] as? String)
    }

    public static var isRelease: Bool {
        #if DEBUG || FREESKY_TESTING
        false
        #else
        true
        #endif
    }
}
