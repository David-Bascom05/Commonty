// Apple's share sheet over the app's window: Save to Files, Save Image,
// AirDrop, other apps
import UIKit

enum Share {
    /// The file at `path` offered; refused as the person's no where they closed it
    static func file(_ path: String) throws {
        let done = DispatchSemaphore(value: 0)
        var went = false
        var wrong: Error?
        DispatchQueue.main.async {
            guard let top = Phone.top() else { wrong = Refusal.failed("no window to share from"); done.signal(); return }
            let sheet = UIActivityViewController(activityItems: [URL(fileURLWithPath: path)], applicationActivities: nil)
            sheet.completionWithItemsHandler = { _, completed, _, error in
                went = completed
                wrong = error
                done.signal()
            }
            top.present(sheet, animated: true)
        }
        done.wait()
        if let wrong { throw wrong }
        if !went { throw Refusal.person }
    }
}
