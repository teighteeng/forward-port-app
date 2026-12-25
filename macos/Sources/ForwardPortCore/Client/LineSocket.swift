import Foundation

enum SocketError: Error, Equatable {
    /// Nobody listens there.
    case noDaemon
    case timedOut
    case lineTooLong
    /// The system's error number.
    case failed(Int32)
}

/// A Unix socket that carries one message per line. One thread reads; any may write or shut
/// it down.
final class LineSocket: @unchecked Sendable {
    private let file: Int32
    /// Only the reading thread uses these.
    private var buffer = Data()
    private var searched = 0
    private let closeFile: @Sendable (Int32) -> Int32

    /// Only a test gives its own `closeFile`.
    init(path: String, closeFile: @escaping @Sendable (Int32) -> Int32 = { close($0) }) throws {
        #if canImport(Darwin)
            let new = socket(AF_UNIX, SOCK_STREAM, 0)
        #else
            let new = socket(AF_UNIX, Int32(SOCK_STREAM.rawValue), 0)
        #endif
        guard new >= 0 else { throw SocketError.failed(errno) }
        file = new
        self.closeFile = closeFile
        // From here on every value is set, so `deinit` also runs when this throws. It is the
        // one place that closes: a second close can hit a file another thread just opened.
        #if canImport(Darwin)
            // Without it, writing to a socket the daemon has closed ends the whole app.
            var on: Int32 = 1
            let size = socklen_t(MemoryLayout<Int32>.size)
            guard setsockopt(file, SOL_SOCKET, SO_NOSIGPIPE, &on, size) == 0 else {
                throw SocketError.failed(errno)
            }
        #endif
        _ = fcntl(file, F_SETFD, FD_CLOEXEC)
        try connect(to: path)
    }

    deinit { _ = closeFile(file) }

    private func connect(to path: String) throws {
        var address = sockaddr_un()
        address.sun_family = sa_family_t(AF_UNIX)
        let bytes = Array(path.utf8)
        // One byte is for the zero at the end.
        guard bytes.count < MemoryLayout.size(ofValue: address.sun_path) else {
            throw SocketError.failed(ENAMETOOLONG)
        }
        withUnsafeMutableBytes(of: &address.sun_path) { $0.copyBytes(from: bytes) }
        let size = socklen_t(MemoryLayout<sockaddr_un>.size)
        let result = withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                #if canImport(Darwin)
                    Darwin.connect(file, $0, size)
                #else
                    Glibc.connect(file, $0, size)
                #endif
            }
        }
        guard result != 0 else { return }
        let code = errno
        throw code == ENOENT || code == ECONNREFUSED ? SocketError.noDaemon : .failed(code)
    }

    /// False when the other side is gone.
    func write(_ data: Data) -> Bool {
        #if canImport(Darwin)
            let flags: Int32 = 0
        #else
            let flags = Int32(MSG_NOSIGNAL)
        #endif
        return data.withUnsafeBytes { bytes in
            var rest = bytes[...]
            while !rest.isEmpty {
                let part = UnsafeRawBufferPointer(rebasing: rest)
                let sent = send(file, part.baseAddress, part.count, flags)
                if sent < 0 && errno == EINTR { continue }
                guard sent > 0 else { return false }
                rest = rest.dropFirst(sent)
            }
            return true
        }
    }

    /// The next line without its newline, or `nil` when the connection is over. A last line
    /// that was cut off does not count.
    func readLine(timeout: TimeInterval? = nil) throws -> Data? {
        let deadline = timeout.map { ProcessInfo.processInfo.systemUptime + $0 }
        var part = [UInt8](repeating: 0, count: 64 * 1024)
        while true {
            // The newline byte, not a character: Swift sees "\r\n" as one character.
            let start = buffer.startIndex + searched
            if let end = buffer[start...].firstIndex(of: UInt8(ascii: "\n")) {
                let line = Data(buffer[..<end])
                buffer = Data(buffer[(end + 1)...])
                searched = 0
                return line
            }
            searched = buffer.count
            guard buffer.count < Wire.maxLine else { throw SocketError.lineTooLong }
            if let deadline { try waitForInput(until: deadline) }
            let count = recv(file, &part, part.count, 0)
            if count < 0 && errno == EINTR { continue }
            guard count > 0 else { return nil }
            buffer.append(contentsOf: part[..<count])
        }
    }

    private func waitForInput(until deadline: TimeInterval) throws {
        while true {
            let left = deadline - ProcessInfo.processInfo.systemUptime
            guard left > 0 else { throw SocketError.timedOut }
            var wanted = pollfd(fd: file, events: Int16(POLLIN), revents: 0)
            let ready = poll(&wanted, 1, Int32((left * 1000).rounded(.up)))
            if ready > 0 { return }
            if ready < 0 && errno != EINTR { throw SocketError.failed(errno) }
        }
    }

    /// Ends a read in another thread. The file itself closes when nobody uses it any more.
    func shutDown() {
        #if canImport(Darwin)
            shutdown(file, SHUT_RDWR)
        #else
            shutdown(file, Int32(SHUT_RDWR))
        #endif
    }
}
