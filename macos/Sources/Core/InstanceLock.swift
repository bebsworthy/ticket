import Darwin
import Foundation

/// One app per world: an advisory lock the kernel drops when the process
/// ends, however it ends.
public final class InstanceLock: Sendable {
    private let descriptor: Int32

    private init(_ descriptor: Int32) { self.descriptor = descriptor }

    /// `nil`: another instance holds it. A lock that cannot be made (a
    /// read-only home) stops nobody.
    public static func acquire(_ file: URL) -> InstanceLock? {
        try? FileManager.default.createDirectory(
            at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        let descriptor = open(file.path, O_RDWR | O_CREAT | O_CLOEXEC, 0o600)
        guard descriptor >= 0 else { return InstanceLock(-1) }
        guard flock(descriptor, LOCK_EX | LOCK_NB) == 0 else {
            close(descriptor)
            return nil
        }
        return InstanceLock(descriptor)
    }

    public func release() { if descriptor >= 0 { close(descriptor) } }
}
