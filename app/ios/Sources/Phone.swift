// What is asked of the phone itself
import UIKit

enum Phone {
    static func top() -> UIViewController? {
        let window = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows).first { $0.isKeyWindow }
            ?? UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows).first
        var top = window?.rootViewController
        while let next = top?.presentedViewController { top = next }
        return top
    }
}
