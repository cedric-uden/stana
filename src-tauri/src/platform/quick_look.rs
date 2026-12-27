//! Shows items in the Quick Look panel, the one Finder opens with the space bar.
//!
//! The panel looks for a controller along the main window's responder chain, so
//! one is added there. The window keeps the keyboard, so the list still handles
//! the arrow keys and the preview follows.

use super::Preview;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSEvent, NSEventType, NSResponder, NSWindow};
use objc2_foundation::{NSInteger, NSString, NSURL};
use objc2_quick_look_ui::{QLPreviewItem, QLPreviewPanel, QLPreviewPanelDataSource};
use std::cell::{OnceCell, RefCell};
use std::path::PathBuf;

struct Ivars {
    window: Weak<NSWindow>,
    item: RefCell<Option<Retained<NSURL>>>,
}

define_class!(
    // SAFETY: NSResponder has no subclassing requirements, and there is no Drop.
    #[unsafe(super(NSResponder))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    struct Controller;

    impl Controller {
        #[unsafe(method(acceptsPreviewPanelControl:))]
        fn accepts(&self, _panel: &QLPreviewPanel) -> bool {
            true
        }

        #[unsafe(method(beginPreviewPanelControl:))]
        fn begin(&self, panel: &QLPreviewPanel) {
            unsafe {
                panel.setDataSource(Some(ProtocolObject::from_ref(self)));
                panel.setDelegate(Some(self));
            }
        }

        #[unsafe(method(endPreviewPanelControl:))]
        fn end(&self, panel: &QLPreviewPanel) {
            unsafe {
                panel.setDataSource(None);
                panel.setDelegate(None);
            }
        }

        /// The panel has the keyboard after a click on it. Hand its unused keys, such
        /// as the arrows, back to the window, along with the keyboard itself.
        #[unsafe(method(previewPanel:handleEvent:))]
        fn handle(&self, _panel: Option<&QLPreviewPanel>, event: &NSEvent) -> bool {
            match self.ivars().window.load() {
                Some(window) if event.r#type() == NSEventType::KeyDown => {
                    window.makeKeyWindow();
                    window.sendEvent(event);
                    true
                }
                _ => false,
            }
        }
    }

    unsafe impl NSObjectProtocol for Controller {}

    unsafe impl QLPreviewPanelDataSource for Controller {
        #[unsafe(method(numberOfPreviewItemsInPreviewPanel:))]
        fn count(&self, _panel: Option<&QLPreviewPanel>) -> NSInteger {
            self.ivars().item.borrow().is_some().into()
        }

        #[unsafe(method_id(previewPanel:previewItemAtIndex:))]
        fn item(
            &self,
            _panel: Option<&QLPreviewPanel>,
            _index: NSInteger,
        ) -> Option<Retained<ProtocolObject<dyn QLPreviewItem>>> {
            self.ivars().item.borrow().clone().map(ProtocolObject::from_retained)
        }
    }
);

// Kept for good, because the window and the panel only hold weak references.
thread_local!(static CONTROLLER: OnceCell<Retained<Controller>> = const { OnceCell::new() });

/// Finds the controller, putting it behind `window` in the responder chain the first time.
fn controller(window: &NSWindow, mtm: MainThreadMarker) -> Retained<Controller> {
    CONTROLLER.with(|cell| {
        cell.get_or_init(|| {
            let new = Controller::alloc(mtm).set_ivars(Ivars { window: Weak::new(window), item: RefCell::new(None) });
            let new: Retained<Controller> = unsafe { msg_send![super(new), init] };
            unsafe {
                new.setNextResponder(window.nextResponder().as_deref());
                window.setNextResponder(Some(&new));
            }
            new
        })
        .clone()
    })
}

/// Returns whether the panel was open for `Close`, and whether it is open now otherwise.
pub fn quick_look(window: &tauri::WebviewWindow, path: Option<PathBuf>, action: Preview) -> Result<bool, String> {
    let mtm = MainThreadMarker::new().ok_or("Quick Look needs the main thread")?;
    let window = window.ns_window().map_err(|e| e.to_string())?;
    // SAFETY: Tauri keeps the window alive during the call, and this is the main thread.
    let window = unsafe { &*window.cast::<NSWindow>() };

    let visible = unsafe { QLPreviewPanel::sharedPreviewPanelExists(mtm) }
        && unsafe { QLPreviewPanel::sharedPreviewPanel(mtm) }.is_some_and(|p| p.isVisible());
    if !visible && action != Preview::Toggle {
        return Ok(false);
    }
    let panel = unsafe { QLPreviewPanel::sharedPreviewPanel(mtm) }.ok_or("Quick Look is not available")?;
    if visible && action != Preview::Update {
        panel.orderOut(None);
        return Ok(action == Preview::Close);
    }

    let path = path.ok_or("Nothing to preview")?;
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    controller(window, mtm).ivars().item.replace(Some(url));
    if !visible {
        panel.orderFront(None);
        unsafe { panel.updateController() };
    }
    unsafe { panel.reloadData() };
    Ok(true)
}
