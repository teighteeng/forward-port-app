import Foundation

public struct StartError: Error, Equatable {
    public let program: String
    /// The system's error number, such as `ENOENT`.
    public let code: Int32
}

/// A daemon that was started and may have ended again.
public final class StartedDaemon: @unchecked Sendable {
    public struct End: Equatable, Sendable {
        /// True also when another daemon already ran.
        public let succeeded: Bool
        /// What it wrote before it was ready.
        public let errors: String
    }

    private let lock = NSLock()
    private var storedEnd: End?

    /// `nil` for as long as it runs.
    public internal(set) var end: End? {
        get { lock.withLock { storedEnd } }
        set { lock.withLock { storedEnd = newValue } }
    }

    init() {}
}

/// The one place that starts a program meant to outlive the app: the daemon, and the helper
/// of the Mac check that proves the method works.
public enum DaemonStarter {
    public static func startDaemon(
        at place: DaemonPlace, environment: [String: String]
    ) throws -> StartedDaemon {
        // Until the daemon has its log file, its error output tells why it cannot start.
        var ends: [Int32] = [0, 0]
        guard pipe(&ends) == 0 else { throw StartError(program: place.program, code: errno) }
        let (reading, writing) = (ends[0], ends[1])
        // Or the daemon would hold its own pipe open for ever.
        for end in ends { _ = fcntl(end, F_SETFD, FD_CLOEXEC) }
        defer { close(writing) }
        let daemon = StartedDaemon()
        do {
            try spawn(
                place.program, place.arguments, environment: environment, errors: writing
            ) { status in
                let output = FileHandle(fileDescriptor: reading, closeOnDealloc: true)
                let errors = (try? output.readToEnd()) ?? Data()
                daemon.end = StartedDaemon.End(
                    succeeded: status() == 0,
                    errors: String(decoding: errors.suffix(2000), as: UTF8.self)
                        .trimmingCharacters(in: .whitespacesAndNewlines))
            }
        } catch {
            close(reading)
            throw error
        }
        return daemon
    }

    /// Starts `program` in its own session, with nothing inherited but `environment`, and
    /// returns its process number. The own session is what should keep it alive after Quit:
    /// macOS may end the processes that share the app's group.
    @discardableResult
    public static func start(
        _ program: String, _ arguments: [String], environment: [String: String]
    ) throws -> Int32 {
        try spawn(program, arguments, environment: environment, errors: nil) { status in
            _ = status()
        }
    }

    /// `watch` runs in a thread of its own. It has to call the function it gets, which waits
    /// for the end and collects the exit status: an ended child that nobody collects stays in
    /// the process list as a zombie.
    @discardableResult
    private static func spawn(
        _ program: String, _ arguments: [String], environment: [String: String],
        errors: Int32?, watch: @escaping @Sendable (() -> Int32) -> Void
    ) throws -> Int32 {
        #if canImport(Darwin)
            var files: posix_spawn_file_actions_t?
            var settings: posix_spawnattr_t?
            // Apple only: close every open file that `files` does not name.
            let closeOthers = POSIX_SPAWN_CLOEXEC_DEFAULT
            let ownSession = POSIX_SPAWN_SETSID
        #else
            var files = posix_spawn_file_actions_t()
            var settings = posix_spawnattr_t()
            let closeOthers: Int32 = 0
            let ownSession: Int32 = 0x80  // glibc's POSIX_SPAWN_SETSID, which Swift does not see
        #endif
        posix_spawn_file_actions_init(&files)
        defer { posix_spawn_file_actions_destroy(&files) }
        posix_spawnattr_init(&settings)
        defer { posix_spawnattr_destroy(&settings) }

        posix_spawn_file_actions_addopen(&files, 0, "/dev/null", O_RDONLY, 0)
        posix_spawn_file_actions_addopen(&files, 1, "/dev/null", O_WRONLY, 0)
        if let errors {
            posix_spawn_file_actions_adddup2(&files, errors, 2)
        } else {
            posix_spawn_file_actions_addopen(&files, 2, "/dev/null", O_WRONLY, 0)
        }

        // A background thread of the app blocks most signals, and a child inherits that.
        var noSignals = sigset_t()
        sigemptyset(&noSignals)
        posix_spawnattr_setsigmask(&settings, &noSignals)
        let flags = Int32(ownSession) | Int32(POSIX_SPAWN_SETSIGMASK) | Int32(closeOthers)
        posix_spawnattr_setflags(&settings, Int16(flags))

        var argv = ([program] + arguments).map { strdup($0) }
        argv.append(nil)
        var envp = environment.map { strdup("\($0.key)=\($0.value)") }
        envp.append(nil)
        defer { for pointer in argv + envp { free(pointer) } }

        var pid: pid_t = 0
        let code = posix_spawn(&pid, program, &files, &settings, argv, envp)
        guard code == 0 else { throw StartError(program: program, code: code) }

        let child = pid
        Thread.detachNewThread {
            watch {
                var status: Int32 = 0
                while waitpid(child, &status, 0) == -1 {
                    guard errno == EINTR else { return -1 }
                }
                return status
            }
        }
        return pid
    }
}
