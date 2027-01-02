// Where the page stands on the screen: between the phone's own bars and above
// the keyboard, as MainActivity.kt puts it on Android. Left to itself, WebKit
// lays the page under the clock and scrolls it up for the keyboard, and it
// stays there
import UIKit
import WebKit

enum Page {
    // --ground, kit.css: what is seen beside the page
    private static let ground = UIColor(red: 0xEE / 255, green: 0xF1 / 255, blue: 0xF5 / 255, alpha: 1)

    /// Called once, at the start: the window may not be there yet
    static func place(tries: Int = 200) {
        DispatchQueue.main.async {
            guard let root = Phone.top()?.view, let page = web(root), let over = page.superview else {
                if tries > 0 { DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { place(tries: tries - 1) } }
                return
            }
            over.backgroundColor = ground
            page.scrollView.contentInsetAdjustmentBehavior = .never
            page.translatesAutoresizingMaskIntoConstraints = false
            let safe = over.safeAreaLayoutGuide
            // on the home bar, and above the keyboard while one is there. Not by
            // the keyboard's own guide: once a keyboard has gone, that stays as
            // high as the bar WebKit puts over it
            let down = page.bottomAnchor.constraint(equalTo: safe.bottomAnchor)
            down.priority = .defaultHigh
            let above = page.bottomAnchor.constraint(lessThanOrEqualTo: over.bottomAnchor)
            NSLayoutConstraint.activate([
                page.topAnchor.constraint(equalTo: safe.topAnchor),
                page.leadingAnchor.constraint(equalTo: safe.leadingAnchor),
                page.trailingAnchor.constraint(equalTo: safe.trailingAnchor),
                above,
                down,
            ])
            keyboard(over, above)
        }
    }

    private static func keyboard(_ over: UIView, _ above: NSLayoutConstraint) {
        var there = false
        func on(_ name: Notification.Name, _ now: Bool?) {
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak over] note in
                guard let over else { return }
                there = now ?? there
                let frame = (note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? NSValue)?.cgRectValue ?? .zero
                let high = there ? max(0, over.bounds.maxY - over.convert(frame, from: nil).minY) : 0
                guard above.constant != -high else { return }
                above.constant = -high
                let time = (note.userInfo?[UIResponder.keyboardAnimationDurationUserInfoKey] as? NSNumber)?.doubleValue ?? 0
                UIView.animate(withDuration: time) { over.layoutIfNeeded() }
            }
        }
        on(UIResponder.keyboardWillShowNotification, true)
        on(UIResponder.keyboardWillChangeFrameNotification, nil)
        on(UIResponder.keyboardWillHideNotification, false)
    }

    private static func web(_ view: UIView) -> WKWebView? {
        (view as? WKWebView) ?? view.subviews.lazy.compactMap { web($0) }.first
    }
}
