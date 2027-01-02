// The person, by Face ID, Touch ID or the phone's passcode
import Foundation
import LocalAuthentication

enum Person {
    /// How long a question goes unanswered before it is taken down
    private static let most: TimeInterval = 120
    /// One unlock opens more than one key: asked once for those that follow
    /// within this, never longer
    private static let holds: TimeInterval = 20
    private static let lock = NSLock()
    private static var held: (LAContext, Date)?

    /// Whether the phone can ask at all: it has a passcode
    static func canBeAsked() throws {
        var why: NSError?
        if LAContext().canEvaluatePolicy(.deviceOwnerAuthentication, error: &why) { return }
        if why?.code == LAError.passcodeNotSet.rawValue { throw Refusal.noPasscode }
        throw Refusal.failed("this iPhone cannot ask who you are: \(why?.localizedDescription ?? "")")
    }

    /// Asked now, whatever was answered before; the answer also opens the
    /// key that is read right after it
    static func ask(_ reason: String) throws { hold(try asked(reason)) }

    /// An answer given a moment ago, or asked for now: for opening keys alone
    static func recent(_ reason: String) throws -> LAContext {
        lock.lock()
        let now = held
        lock.unlock()
        if let (context, at) = now, Date().timeIntervalSince(at) < holds { return context }
        let context = try asked(reason)
        hold(context)
        return context
    }

    private static func hold(_ context: LAContext) {
        lock.lock()
        held = (context, Date())
        lock.unlock()
    }

    /// The app locked: what was answered opens nothing more
    static func forget() {
        lock.lock()
        held?.0.invalidate()
        held = nil
        lock.unlock()
    }

    private static func asked(_ reason: String) throws -> LAContext {
        try canBeAsked()
        let context = LAContext()
        let answered = DispatchSemaphore(value: 0)
        var yes = false
        context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason) { ok, _ in
            yes = ok
            answered.signal()
        }
        if answered.wait(timeout: .now() + most) == .timedOut {
            context.invalidate()
            throw Refusal.person
        }
        if !yes { throw Refusal.person }
        return context
    }
}
