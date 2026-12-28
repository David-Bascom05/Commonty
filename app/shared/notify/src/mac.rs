//! The Mac's notification center. It is there for an app bundle only, and
//! asking it from anything else ends the process
use crate::{Pressed, Shown, System};
use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, AnyThread, DefinedClass};
use objc2_foundation::{NSArray, NSBundle, NSError, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest, UNNotificationResponse, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};

define_class!(
    // SAFETY: NSObject has no rule for its subclasses, and this has no Drop
    #[unsafe(super(NSObject))]
    #[name = "CommontyNotifications"]
    #[ivars = Pressed]
    struct Ear;

    // SAFETY: NSObjectProtocol asks nothing
    unsafe impl NSObjectProtocol for Ear {}

    // SAFETY: the method has the protocol's own signature
    unsafe impl UNUserNotificationCenterDelegate for Ear {
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn answered(&self, _: &UNUserNotificationCenter, r: &UNNotificationResponse, done: &DynBlock<dyn Fn()>) {
            self.ivars()(&r.notification().request().identifier().to_string());
            done.call(());
        }
    }
);

struct Center {
    // the center holds its delegate weakly
    _ear: Retained<Ear>,
}

// SAFETY: made, used and dropped on the board's own thread; the center calls
// the delegate, whose only part is Send and Sync
unsafe impl Send for Center {}

pub fn open(pressed: Pressed) -> Option<Box<dyn System>> {
    if NSBundle::mainBundle().bundleIdentifier().is_none() {
        eprintln!("notifications: none outside the app's bundle");
        return None;
    }
    let ear = Ear::alloc().set_ivars(pressed);
    // SAFETY: NSObject's init
    let ear: Retained<Ear> = unsafe { msg_send![super(ear), init] };
    let center = UNUserNotificationCenter::currentNotificationCenter();
    center.setDelegate(Some(ProtocolObject::from_ref(&*ear)));
    // the Mac asks the person the first time, and shows none until they say yes
    let asked = RcBlock::new(|yes: Bool, _: *mut NSError| {
        if !yes.as_bool() {
            eprintln!("notifications: turned off for Commonty on this Mac");
        }
    });
    center.requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert, &asked);
    Some(Box::new(Center { _ear: ear }))
}

impl System for Center {
    fn show(&mut self, n: &Shown) {
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(&n.title));
        content.setBody(&NSString::from_str(&n.text));
        // one of the same identifier takes the place of the first
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&NSString::from_str(&n.key), &content, None);
        UNUserNotificationCenter::currentNotificationCenter().addNotificationRequest_withCompletionHandler(&request, None);
    }

    fn take(&mut self, keys: &[String]) {
        let keys: Vec<_> = keys.iter().map(|k| NSString::from_str(k)).collect();
        UNUserNotificationCenter::currentNotificationCenter().removeDeliveredNotificationsWithIdentifiers(&NSArray::from_retained_slice(&keys));
    }
}
