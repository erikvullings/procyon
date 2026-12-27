//! The "Open in Procyon" entry of Finder's Services menu (task 0540). `Info.plist` declares the
//! service (`NSServices`); this provides the object macOS calls with the selected folders.

use std::cell::RefCell;
use std::path::PathBuf;

use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{AnyThread, DefinedClass, MainThreadMarker, define_class, msg_send};
use objc2_app_kit::{NSApplication, NSPasteboard};
use objc2_foundation::NSString;

use crate::clipboard::read_file_references;

type Callback = Box<dyn Fn(Vec<PathBuf>)>;

struct Ivars {
    open: Callback,
}

define_class!(
    // SAFETY:
    // - `NSObject` has no subclassing requirements beyond calling `init`.
    // - `OpenService` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[ivars = Ivars]
    struct OpenService;

    impl OpenService {
        /// The selector is `NSMessage` from `Info.plist` plus AppKit's fixed `userData:error:`.
        #[unsafe(method(openInProcyon:userData:error:))]
        fn open_in_procyon(
            &self,
            pasteboard: &NSPasteboard,
            _user_data: Option<&NSString>,
            _error: *mut *mut NSString,
        ) {
            let paths = read_file_references(pasteboard);
            if !paths.is_empty() {
                (self.ivars().open)(paths);
            }
        }
    }
);

impl OpenService {
    fn new(open: Callback) -> Retained<Self> {
        let this = Self::alloc().set_ivars(Ivars { open });
        // SAFETY: `NSObject`'s `init`.
        unsafe { msg_send![super(this), init] }
    }
}

thread_local! {
    /// AppKit does not retain the services provider.
    static PROVIDER: RefCell<Option<Retained<OpenService>>> = const { RefCell::new(None) };
}

/// Calls `open` with the folders chosen through the service. Does nothing off the main thread.
pub fn register_open_service(open: impl Fn(Vec<PathBuf>) + 'static) {
    let Some(main_thread) = MainThreadMarker::new() else {
        return;
    };
    let provider = OpenService::new(Box::new(open));
    // SAFETY: the provider answers the selector `Info.plist` names and outlives the application.
    unsafe {
        NSApplication::sharedApplication(main_thread).setServicesProvider(Some(&provider));
    }
    PROVIDER.with(|slot| *slot.borrow_mut() = Some(provider));
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::mpsc;

    use objc2::msg_send;
    use objc2_app_kit::NSPasteboard;
    use objc2_foundation::NSString;

    use super::OpenService;
    use crate::clipboard::write_file_references;

    #[test]
    fn the_service_message_opens_the_folders_on_its_pasteboard() {
        let directory = tempfile::tempdir().expect("temp dir");
        let folder = directory.path().canonicalize().expect("canonical");
        let pasteboard = NSPasteboard::pasteboardWithUniqueName();
        write_file_references(&pasteboard, std::slice::from_ref(&folder)).expect("write");
        let (sender, receiver) = mpsc::channel::<Vec<PathBuf>>();
        let service = OpenService::new(Box::new(move |paths| {
            sender.send(paths).expect("send");
        }));
        let no_user_data: Option<&NSString> = None;
        let no_error: *mut *mut NSString = std::ptr::null_mut();

        // SAFETY: the selector and argument types of `open_in_procyon`.
        unsafe {
            let _: () = msg_send![
                &*service,
                openInProcyon: &*pasteboard,
                userData: no_user_data,
                error: no_error
            ];
        }

        assert_eq!(receiver.try_recv().expect("opened"), vec![folder]);
    }
}
