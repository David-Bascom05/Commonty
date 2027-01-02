// iOS's own time for Photos' new ones while Commonty is locked or off the
// screen: a BGProcessingTask, which iOS starts when it likes, in the app's own
// process, and ends when it likes. Rust waits for it, sends, and says when the
// next may be (app/photos/src/photos_iphone.rs, `jobs`)
import BackgroundTasks
import Foundation

enum Job {
    // as Info.plist has it
    private static let name = "org.commonty.app.photos"
    private static let change = NSCondition()
    private static var begun = false
    private static var over = false
    private static var task: BGTask?

    /// Before the app has started: iOS takes no such word later
    static func ready() {
        if !BGTaskScheduler.shared.register(forTaskWithIdentifier: name, using: nil, launchHandler: start) {
            NSLog("photos: iOS takes no background task of Commonty's")
        }
    }

    private static func start(_ new: BGTask) {
        change.lock()
        defer { change.unlock() }
        // one at a time
        if begun { new.setTaskCompleted(success: false); return }
        new.expirationHandler = { change.lock(); over = true; change.unlock() }
        (begun, over, task) = (true, false, new)
        change.broadcast()
    }

    /// Returns once iOS has started it
    static func wait() {
        change.lock()
        while !begun { change.wait() }
        change.unlock()
    }

    /// Whether it may still go on
    static var goes: Bool {
        change.lock()
        defer { change.unlock() }
        return begun && !over
    }

    static func done(_ well: Bool) {
        change.lock()
        let ended = task
        (begun, over, task) = (false, false, nil)
        change.unlock()
        ended?.setTaskCompleted(success: well)
    }

    /// The next one, in so many seconds at the earliest, in place of the one
    /// asked for before; "": none
    static func plan(_ after: String) throws {
        guard let seconds = TimeInterval(after) else { BGTaskScheduler.shared.cancel(taskRequestWithIdentifier: name); return }
        let next = BGProcessingTaskRequest(identifier: name)
        next.requiresNetworkConnectivity = true
        // whether only while charging is the person's setting, looked at in Rust before each part
        next.requiresExternalPower = false
        next.earliestBeginDate = Date(timeIntervalSinceNow: seconds)
        do { try BGTaskScheduler.shared.submit(next) } catch { throw Refusal.failed("iOS plans no background task: \(error.localizedDescription)") }
    }

    #if targetEnvironment(simulator)
    /// Apple's simulator starts no background task: a test says it has (signintest.rs)
    static func begin() {
        change.lock()
        (begun, over) = (true, false)
        change.broadcast()
        change.unlock()
    }
    #endif
}
