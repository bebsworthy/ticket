import Foundation

/// The agent's log. launchd appends to it for ever, so every start begins a
/// new file (the previous one is kept once) and a long run is trimmed.
public struct LogFile: Sendable {
    static let trimAbove: UInt64 = 4 << 20
    static let trimTo: UInt64 = 256 << 10

    public let url: URL
    /// Still a `.log`, so "Show log" opens it.
    public var previous: URL { url.deletingPathExtension().appendingPathExtension("1.log") }

    public init(_ url: URL) { self.url = url }

    /// Begin a new file. Only while the agent is not loaded: launchd opens
    /// the path again at each launch.
    public func rotate() throws {
        let manager = FileManager.default
        try manager.createDirectory(
            at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        guard size > 0 else { return }
        trim()
        if manager.fileExists(atPath: previous.path) { try manager.removeItem(at: previous) }
        try manager.moveItem(at: url, to: previous)
    }

    /// Cut a long file down to its end, in place: the server appends, so it
    /// goes on after what is left.
    public func trim() {
        guard size > Self.trimAbove, let tail = read(last: Self.trimTo),
            let handle = try? FileHandle(forWritingTo: url)
        else { return }
        defer { try? handle.close() }
        try? handle.truncate(atOffset: 0)
        try? handle.write(contentsOf: tail)
    }

    /// Why the server exited: the last `error:` line, `nil` when none.
    public var lastError: String? {
        guard let tail = read(last: 16 << 10) else { return nil }
        return Self.lastError(in: String(decoding: tail, as: UTF8.self))
    }

    static func lastError(in text: String) -> String? {
        for line in text.split(whereSeparator: \.isNewline).reversed() {
            let line = line.trimmingCharacters(in: .whitespaces)
            if line.hasPrefix("error: ") { return tidy(String(line.dropFirst(7))) }
            if line.hasPrefix("thread '"), line.contains("panicked") { return tidy(line) }
        }
        return nil
    }

    /// One printable line for a menu.
    private static func tidy(_ text: String) -> String {
        let plain = String(String.UnicodeScalarView(
            text.unicodeScalars.filter { !CharacterSet.controlCharacters.contains($0) }))
        return plain.truncated(to: 160)
    }

    private var size: UInt64 {
        let attributes = try? FileManager.default.attributesOfItem(atPath: url.path)
        return (attributes?[.size] as? NSNumber)?.uint64Value ?? 0
    }

    private func read(last count: UInt64) -> Data? {
        guard let handle = try? FileHandle(forReadingFrom: url) else { return nil }
        defer { try? handle.close() }
        guard let end = try? handle.seekToEnd() else { return nil }
        try? handle.seek(toOffset: end > count ? end - count : 0)
        return try? handle.read(upToCount: Int(count))
    }
}

extension String {
    /// At most `limit` characters, with an ellipsis when shortened.
    func truncated(to limit: Int) -> String {
        guard count > limit else { return self }
        let kept = prefix(max(0, limit - 1))
        return kept.trimmingCharacters(in: .whitespaces) + "…"
    }
}
