import Foundation

public struct StartError: Error, Equatable {
    public let program: String
    /// The system's error number, such as `ENOENT`.
    public let code: Int32
}

/// The one place that starts a program meant to outlive the app. The daemon will start
/// here (task M2); until then only the Mac check uses it, to prove the method works.
public enum DaemonStarter {
    /// Starts `program` in its own session, with nothing inherited but `environment`, and
    /// returns its process number. The own session is what should keep it alive after Quit:
    /// macOS may end the processes that share the app's group.
    @discardableResult
    public static func start(
        _ program: String, _ arguments: [String], environment: [String: String]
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
        posix_spawn_file_actions_addopen(&files, 2, "/dev/null", O_WRONLY, 0)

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
        defer { (argv + envp).forEach { free($0) } }

        var pid: pid_t = 0
        let code = posix_spawn(&pid, program, &files, &settings, argv, envp)
        guard code == 0 else { throw StartError(program: program, code: code) }

        // Collect the exit status, or an ended child stays in the process list as a zombie.
        let child = pid
        Thread.detachNewThread {
            var status: Int32 = 0
            while waitpid(child, &status, 0) == -1 && errno == EINTR {}
        }
        return pid
    }
}
