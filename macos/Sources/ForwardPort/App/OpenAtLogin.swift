import ForwardPortCore
import ServiceManagement

// Looked up on 2026-12-25 at developer.apple.com/documentation/servicemanagement/smappservice:
// all of it exists since macOS 13 and none is deprecated.

/// What macOS knows about this app and the login. Asked each time, never kept here.
enum OpenAtLogin {
    static var now: LoginItem {
        switch SMAppService.mainApp.status {
        case .enabled: .on
        case .requiresApproval: .needsApproval
        // An app that was never registered can also be "not found".
        case .notRegistered, .notFound: .off
        @unknown default: .off
        }
    }

    /// The number of the error, if macOS gave one.
    static func change(to wanted: Bool) -> Int? {
        do {
            if wanted {
                try SMAppService.mainApp.register()
            } else {
                try SMAppService.mainApp.unregister()
            }
            return nil
        } catch {
            return (error as NSError).code
        }
    }

    static func openSystemSettings() { SMAppService.openSystemSettingsLoginItems() }
}
