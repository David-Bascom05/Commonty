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
            NSLayoutConstraint.activate([
                page.topAnchor.constraint(equalTo: safe.topAnchor),
                page.leadingAnchor.constraint(equalTo: safe.leadingAnchor),
                page.trailingAnchor.constraint(equalTo: safe.trailingAnchor),
                // the keyboard's guide stands on the safe area while no keyboard is there
                page.bottomAnchor.constraint(equalTo: over.keyboardLayoutGuide.topAnchor),
            ])
        }
    }

    private static func web(_ view: UIView) -> WKWebView? {
        (view as? WKWebView) ?? view.subviews.lazy.compactMap { web($0) }.first
    }
}
