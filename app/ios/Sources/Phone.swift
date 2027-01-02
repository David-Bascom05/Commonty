// What the phone says of itself and of the app on it, and what it is asked to
// do for the app. Seen from a thread of Rust's, so nothing here touches UIKit
// but on the main one
import Network
import UIKit

enum Phone {
    private static let lock = NSLock()
    private static var front = true
    private static var locked = false
    private static var metered = true
    private static var resting: UIBackgroundTaskIdentifier = .invalid
    // iOS says the time off the screen is over
    private static var spent = false
    private static var cover: UIView?
    private static let network = NWPathMonitor()

    /// "iPhone": its exact kind and its owner's name for it are told to no app
    static var model: String {
        Thread.isMainThread ? UIDevice.current.model : DispatchQueue.main.sync { UIDevice.current.model }
    }

    /// From now on the phone's news are kept for `state`. Called once, at the start
    static func watch() {
        let heard = DispatchSemaphore(value: 0)
        network.pathUpdateHandler = { path in keep { metered = path.isExpensive || path.isConstrained }; heard.signal() }
        network.start(queue: .global(qos: .utility))
        // what network it is, known before anything asks
        _ = heard.wait(timeout: .now() + 2)
        DispatchQueue.main.sync {
            let app = UIApplication.shared
            // iOS can start the app with no screen, for a background task (Job.swift)
            if app.applicationState == .background { keep { front = false } }
            locked = !app.isProtectedDataAvailable
            on(UIApplication.didEnterBackgroundNotification) { left() }
            on(UIApplication.willEnterForegroundNotification) { back() }
            on(UIApplication.protectedDataWillBecomeUnavailableNotification) { keep { locked = true } }
            on(UIApplication.protectedDataDidBecomeAvailableNotification) { keep { locked = false } }
        }
    }

    static var state: Data {
        lock.lock()
        defer { lock.unlock() }
        let said: [String: Bool] = ["front": front, "locked": locked, "metered": metered, "granted": front || (resting != .invalid && !spent)]
        return (try? JSONSerialization.data(withJSONObject: said)) ?? Data()
    }

    /// The app has locked and has no more to do off the screen: the phone may stop it
    static func rest() {
        DispatchQueue.main.async { if UIApplication.shared.applicationState == .background { end() } }
    }

    /// This folder, made if it is not there, goes into no backup, iCloud's or a computer's
    static func noBackup(_ path: String) throws {
        var folder = URL(fileURLWithPath: path, isDirectory: true)
        let home = URL(fileURLWithPath: NSHomeDirectory(), isDirectory: true).resolvingSymlinksInPath().path + "/"
        guard folder.resolvingSymlinksInPath().path.hasPrefix(home) else { throw Refusal.failed("\(path) is not in the app's own folder") }
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try folder.setResourceValues(values)
    }

    /// The app's own page in Settings: no app may open the one for the passcode
    static func settings() {
        DispatchQueue.main.async {
            if let url = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(url) }
        }
    }

    static func top() -> UIViewController? {
        let window = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows).first { $0.isKeyWindow }
            ?? UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows).first
        var top = window?.rootViewController
        while let next = top?.presentedViewController { top = next }
        return top
    }

    private static func on(_ name: Notification.Name, _ then: @escaping () -> Void) {
        NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { _ in then() }
    }

    private static func keep(_ change: () -> Void) {
        lock.lock()
        change()
        lock.unlock()
    }

    // off the screen: the phone keeps a picture of the window for its list of
    // open apps, so a plain sheet covers it first; and a little time is asked
    // for, in which Rust locks the app before the phone stops it
    private static func left() {
        if cover == nil, let window = top()?.view.window {
            let sheet = UIView(frame: window.bounds)
            sheet.backgroundColor = .systemBackground
            sheet.autoresizingMask = [.flexibleWidth, .flexibleHeight]
            window.addSubview(sheet)
            cover = sheet
        }
        // the time over, it is not given back here: iOS would stop the app as it
        // is, its keys in memory. Rust locks and then gives it back (`rest`);
        // an app that does not is ended by iOS, and its keys with it
        let task = UIApplication.shared.beginBackgroundTask(withName: "lock") { keep { spent = true } }
        keep { front = false; resting = task; spent = false }
    }

    private static func back() {
        keep { front = true }
        cover?.removeFromSuperview()
        cover = nil
        end()
    }

    private static func end() {
        var task = UIBackgroundTaskIdentifier.invalid
        keep { task = resting; resting = .invalid; spent = false }
        if task != .invalid { UIApplication.shared.endBackgroundTask(task) }
    }
}
