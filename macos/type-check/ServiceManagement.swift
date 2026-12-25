// Stand-in for Apple's ServiceManagement, see run.sh. Only what the app uses, with the signatures
// from developer.apple.com/documentation/servicemanagement/smappservice, looked up on 2026-12-25.

@_exported import Foundation

open class SMAppService: NSObject {
    public enum Status: Int, @unchecked Sendable {
        case notRegistered, enabled, requiresApproval, notFound
    }
    public class var mainApp: SMAppService { fatalError() }
    public var status: Status { fatalError() }
    public func register() throws {}
    public func unregister() throws {}
    public class func openSystemSettingsLoginItems() {}
}
