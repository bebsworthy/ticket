import Darwin
import Foundation

/// A file as it is now: device and inode name it, the rest dates it.
public struct FileIdentity: Sendable, Equatable {
    public var device: UInt64
    public var inode: UInt64
    public var size: Int64
    public var modified: TimeInterval

    public init(device: UInt64, inode: UInt64, size: Int64, modified: TimeInterval) {
        self.device = device
        self.inode = inode
        self.size = size
        self.modified = modified
    }
}

/// What the kernel knows about a process of this user.
public struct ProcessIdentity: Sendable, Equatable {
    public var started: TimeInterval
    /// The program file it runs, even when that was replaced since.
    public var image: FileIdentity?

    public init(started: TimeInterval, image: FileIdentity?) {
        self.started = started
        self.image = image
    }
}

public protocol SystemProbing: Sendable {
    func isAlive(_ pid: Int32) -> Bool
    /// Whether `pid` holds a listening TCP socket on `port`.
    func listens(_ pid: Int32, port: Int) -> Bool
    func process(_ pid: Int32) -> ProcessIdentity?
    /// Symbolic links are followed.
    func file(_ path: String) -> FileIdentity?
    func isExecutableFile(_ path: String) -> Bool
}

public enum Staleness {
    /// Whether the binary installed at the running server's path is not the
    /// one it runs. `cargo install` replaces the file, so the inode decides;
    /// its modification time is the build's and can be older than the server.
    /// Without an image the modification time is compared with the start.
    public static func isStale(process: ProcessIdentity?, installed: FileIdentity?) -> Bool {
        guard let process, let installed else { return false }
        guard let image = process.image else { return installed.modified > process.started }
        if image.device == installed.device, image.inode == installed.inode {
            // Overwritten in place.
            return installed.modified > process.started
        }
        // A reinstall of the same build changes nothing.
        return image.size != installed.size || image.modified != installed.modified
    }
}

public struct SystemProbe: SystemProbing {
    public init() {}

    public func isAlive(_ pid: Int32) -> Bool {
        guard pid > 0 else { return false }
        return kill(pid, 0) == 0 || errno == EPERM
    }

    public func listens(_ pid: Int32, port: Int) -> Bool {
        guard pid > 0 else { return false }
        let stride = MemoryLayout<proc_fdinfo>.stride
        let needed = proc_pidinfo(pid, PROC_PIDLISTFDS, 0, nil, 0)
        guard needed > 0 else { return false }
        // Room for files opened meanwhile.
        var fds = [proc_fdinfo](repeating: proc_fdinfo(), count: Int(needed) / stride + 32)
        let got = fds.withUnsafeMutableBytes {
            proc_pidinfo(pid, PROC_PIDLISTFDS, 0, $0.baseAddress, Int32($0.count))
        }
        guard got > 0 else { return false }
        for fd in fds.prefix(Int(got) / stride) where fd.proc_fdtype == UInt32(PROX_FDTYPE_SOCKET) {
            var info = socket_fdinfo()
            let size = Int32(MemoryLayout<socket_fdinfo>.size)
            guard proc_pidfdinfo(pid, fd.proc_fd, PROC_PIDFDSOCKETINFO, &info, size) == size,
                info.psi.soi_kind == Int32(SOCKINFO_TCP)
            else { continue }
            let tcp = info.psi.soi_proto.pri_tcp
            let local = UInt16(truncatingIfNeeded: tcp.tcpsi_ini.insi_lport).byteSwapped
            if tcp.tcpsi_state == Int32(TSI_S_LISTEN), Int(local) == port { return true }
        }
        return false
    }

    public func process(_ pid: Int32) -> ProcessIdentity? {
        guard pid > 0 else { return nil }
        var info = proc_bsdinfo()
        let size = Int32(MemoryLayout<proc_bsdinfo>.size)
        guard proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &info, size) == size else { return nil }
        let started =
            TimeInterval(info.pbi_start_tvsec) + TimeInterval(info.pbi_start_tvusec) / 1_000_000
        return ProcessIdentity(started: started, image: image(pid))
    }

    /// The mapping of the program itself, found by the process's own path.
    private func image(_ pid: Int32) -> FileIdentity? {
        var buffer = [UInt8](repeating: 0, count: 4 * Int(MAXPATHLEN))
        let length = proc_pidpath(pid, &buffer, UInt32(buffer.count))
        guard length > 0 else { return nil }
        let path = buffer.prefix(Int(length))
        var address: UInt64 = 0
        let size = Int32(MemoryLayout<proc_regionwithpathinfo>.size)
        for _ in 0..<256 {
            var region = proc_regionwithpathinfo()
            guard proc_pidinfo(pid, PROC_PIDREGIONPATHINFO, address, &region, size) == size else {
                return nil
            }
            let stat = region.prp_vip.vip_vi.vi_stat
            let name = withUnsafeBytes(of: &region.prp_vip.vip_path) { Array($0.prefix { $0 != 0 }) }
            if stat.vst_ino != 0, name.elementsEqual(path) {
                return FileIdentity(
                    device: UInt64(stat.vst_dev), inode: stat.vst_ino, size: stat.vst_size,
                    modified: TimeInterval(stat.vst_mtime)
                        + TimeInterval(stat.vst_mtimensec) / 1_000_000_000)
            }
            let next = region.prp_prinfo.pri_address &+ region.prp_prinfo.pri_size
            guard next > address else { return nil }
            address = next
        }
        return nil
    }

    public func file(_ path: String) -> FileIdentity? {
        var info = stat()
        guard stat(path, &info) == 0, info.st_mode & S_IFMT == S_IFREG else { return nil }
        return FileIdentity(
            device: UInt64(UInt32(bitPattern: info.st_dev)), inode: info.st_ino, size: info.st_size,
            modified: TimeInterval(info.st_mtimespec.tv_sec)
                + TimeInterval(info.st_mtimespec.tv_nsec) / 1_000_000_000)
    }

    public func isExecutableFile(_ path: String) -> Bool {
        file(path) != nil && access(path, X_OK) == 0
    }
}
