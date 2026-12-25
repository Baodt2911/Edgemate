//! macOS notifications (`UNUserNotificationCenter`). Name and logo are the application bundle's.
use super::{Desktop, OnClick};
use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{Bool, ProtocolObject};
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_foundation::{NSArray, NSBundle, NSError, NSObject, NSObjectProtocol, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotification, UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse, UNNotificationSound,
    UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Delegate` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[ivars = OnClick]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl UNUserNotificationCenterDelegate for Delegate {
        /// Without this macOS shows no banner while Edgemate is the active application (another
        /// chat is open in the dock).
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(&self, _center: &UNUserNotificationCenter, _notification: &UNNotification, done: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>) {
            done.call((UNNotificationPresentationOptions::Banner | UNNotificationPresentationOptions::List | UNNotificationPresentationOptions::Sound,));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(&self, _center: &UNUserNotificationCenter, response: &UNNotificationResponse, done: &DynBlock<dyn Fn()>) {
            // The notification is named after its chat. There are no buttons, and a dismissal is
            // not reported: this is a click.
            (self.ivars())(&response.notification().request().identifier().to_string());
            done.call(());
        }
    }
);

pub struct MacOs {
    /// The delegate (the center itself keeps no hold of it); None: not run from a bundle (a dev
    /// build), where the notification center cannot be used at all.
    delegate: Option<Retained<Delegate>>,
}

impl MacOs {
    pub(super) fn new(on_click: OnClick) -> Self {
        let delegate = NSBundle::mainBundle().bundleIdentifier().map(|_| {
            let d = Delegate::alloc().set_ivars(on_click);
            // SAFETY: NSObject's `init`, on a freshly allocated object.
            let d: Retained<Delegate> = unsafe { msg_send![super(d), init] };
            UNUserNotificationCenter::currentNotificationCenter().setDelegate(Some(ProtocolObject::from_ref(&*d)));
            d
        });
        Self { delegate }
    }
}

impl Desktop for MacOs {
    fn show(&mut self, conv: &str, body: &str) {
        if self.delegate.is_none() {
            return;
        }
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str("Edgemate"));
        content.setBody(&NSString::from_str(body));
        content.setSound(Some(&UNNotificationSound::defaultSound()));
        // The same name again replaces the chat's earlier notification.
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(&NSString::from_str(conv), &content, None);
        // macOS asks the user the first time only; afterwards this answers at once.
        let add = RcBlock::new(move |granted: Bool, _error: *mut NSError| {
            if granted.as_bool() {
                UNUserNotificationCenter::currentNotificationCenter().addNotificationRequest_withCompletionHandler(&request, None);
            }
        });
        UNUserNotificationCenter::currentNotificationCenter().requestAuthorizationWithOptions_completionHandler(UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound, &add);
    }

    fn withdraw(&mut self, conv: &str) {
        if self.delegate.is_some() {
            UNUserNotificationCenter::currentNotificationCenter().removeDeliveredNotificationsWithIdentifiers(&NSArray::from_retained_slice(&[NSString::from_str(conv)]));
        }
    }
}
