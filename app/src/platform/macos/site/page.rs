//! One web view and what WebKit tells about it.

use super::guard::{judge, Ask, Frame, Verdict};
use block2::{DynBlock, RcBlock};
use gpui::{App, NativeView, Pixels, Size, Window};
use navgator_local::address;
use objc2::{
    class, define_class, msg_send,
    rc::{autoreleasepool, Retained},
    runtime::ProtocolObject,
    DefinedClass, MainThreadMarker, MainThreadOnly,
};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSResponder,
};
use objc2_foundation::{
    NSDate, NSError, NSHTTPURLResponse, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize,
    NSString, NSURLRequest, NSURL, NSUUID,
};
use objc2_web_kit::{
    WKAudiovisualMediaTypes, WKContentRuleList, WKFrameInfo, WKMediaCaptureType, WKNavigation,
    WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate, WKNavigationResponse,
    WKNavigationResponsePolicy, WKNavigationType, WKPermissionDecision, WKSecurityOrigin,
    WKUIDelegate, WKWebView, WKWebViewConfiguration, WKWebsiteDataStore, WKWindowFeatures,
};
use std::{cell::Cell, cell::RefCell, ptr::NonNull};
use tokio::sync::mpsc::UnboundedSender;
use url::Url;

/// Sign-ins of the previews live here, apart from those of Safari.
const STORE: [u8; 16] = *b"navgator-preview";
/// The default string names no browser, and some sites then refuse.
const BROWSER: &str = "Version/26.0 Safari/605.1.15";

#[derive(Debug)]
pub(super) enum News {
    Status(u16),
    /// The first bytes of the page are there.
    Committed,
    Finished,
    /// Not finished, but long enough on the screen.
    Settled,
    Failed(String),
    Died,
    Outside(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Edit {
    SelectAll,
    Copy,
    Cut,
    Paste,
    Undo,
    Redo,
    Back,
    Forward,
}

struct Ears {
    number: u64,
    news: UnboundedSender<(u64, News)>,
    /// The page is on this Mac or in its network, so it may ask there.
    private: Cell<bool>,
    /// A click started the last step of the page.
    click: Cell<bool>,
    rules: RefCell<Option<Retained<WKContentRuleList>>>,
}

define_class!(
    // SAFETY: NSObject has no rules for its subclasses, and this one has no
    // `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NavgatorSiteDelegate"]
    #[ivars = Ears]
    struct Delegate;

    // SAFETY: nothing to promise.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: the signatures are those of the protocol.
    unsafe impl WKNavigationDelegate for Delegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn may_open(
            &self,
            web: &WKWebView,
            action: &WKNavigationAction,
            decide: &DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            let allowed = self.judge(web, action);
            decide.call((if allowed {
                WKNavigationActionPolicy::Allow
            } else {
                WKNavigationActionPolicy::Cancel
            },));
        }

        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn may_show(
            &self,
            _: &WKWebView,
            answer: &WKNavigationResponse,
            decide: &DynBlock<dyn Fn(WKNavigationResponsePolicy)>,
        ) {
            let allowed = self.look_at(answer);
            decide.call((if allowed {
                WKNavigationResponsePolicy::Allow
            } else {
                WKNavigationResponsePolicy::Cancel
            },));
        }

        #[unsafe(method(webView:didCommitNavigation:))]
        fn committed(&self, _: &WKWebView, _: Option<&WKNavigation>) {
            self.tell(News::Committed);
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn finished(&self, _: &WKWebView, _: Option<&WKNavigation>) {
            self.tell(News::Finished);
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn failed_early(&self, _: &WKWebView, _: Option<&WKNavigation>, error: &NSError) {
            self.failed(error);
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn failed_late(&self, _: &WKWebView, _: Option<&WKNavigation>, error: &NSError) {
            self.failed(error);
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn died(&self, _: &WKWebView) {
            self.tell(News::Died);
        }
    }

    // SAFETY: the signatures are those of the protocol. Without the other
    // methods WebKit refuses: no script dialogs and no file pickers.
    unsafe impl WKUIDelegate for Delegate {
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn new_window(
            &self,
            _: &WKWebView,
            _: &WKWebViewConfiguration,
            action: &WKNavigationAction,
            _: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            // WebKit asks only after a click, because scripts may not open
            // windows by themselves.
            let url = address_of(action);
            let ears = self.ivars();
            let open = address::web(&url)
                .is_some_and(|url| ears.private.get() || !address::is_private(&url));
            if open {
                self.tell(News::Outside(url));
            }
            None
        }

        #[unsafe(method(webView:requestMediaCapturePermissionForOrigin:initiatedByFrame:type:decisionHandler:))]
        fn camera(
            &self,
            _: &WKWebView,
            _: &WKSecurityOrigin,
            _: &WKFrameInfo,
            _: WKMediaCaptureType,
            decide: &DynBlock<dyn Fn(WKPermissionDecision)>,
        ) {
            decide.call((WKPermissionDecision::Deny,));
        }
    }
);

fn address_of(action: &WKNavigationAction) -> String {
    // SAFETY: a getter without conditions.
    let url = unsafe { action.request() }.URL();
    url.and_then(|url| url.absoluteString())
        .map(|url| url.to_string())
        .unwrap_or_default()
}

impl Delegate {
    fn new(ears: Ears, main: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(main).set_ivars(ears);
        // SAFETY: `init` of NSObject.
        unsafe { msg_send![super(this), init] }
    }

    fn tell(&self, news: News) {
        let ears = self.ivars();
        // The receiver is gone when the app ends.
        let _ = ears.news.send((ears.number, news));
    }

    fn judge(&self, web: &WKWebView, action: &WKNavigationAction) -> bool {
        let ears = self.ivars();
        let url = address_of(action);
        // SAFETY: getters without conditions.
        let (frame, click, download) = unsafe {
            let frame = match action.targetFrame() {
                None => Frame::New,
                Some(frame) if frame.isMainFrame() => Frame::Main,
                Some(_) => Frame::Inner,
            };
            let click = action.navigationType() == WKNavigationType::LinkActivated;
            (frame, click, action.shouldPerformDownload())
        };
        let verdict = judge(&Ask {
            url: &url,
            frame,
            click,
            download,
            from_private: ears.private.get(),
        });
        if frame == Frame::Main {
            ears.click.set(click);
        }
        match verdict {
            Verdict::Allow => {
                if let (Frame::Main, Some(url)) = (frame, address::web(&url)) {
                    if !self.guard(web, address::is_private(&url)) {
                        self.tell(News::Failed("Your network is not safe from it".to_string()));
                        return false;
                    }
                }
            }
            Verdict::Outside => self.tell(News::Outside(url)),
            Verdict::Block if frame == Frame::Main => {
                self.tell(News::Failed(format!("The preview does not open {url}")));
            }
            Verdict::Block => {}
        }
        verdict == Verdict::Allow
    }

    /// Put the rules in place for a page of this kind. `false` when they are
    /// missing.
    fn guard(&self, web: &WKWebView, private: bool) -> bool {
        let ears = self.ivars();
        // SAFETY: calls without conditions, on the main thread.
        unsafe {
            let controller = web.configuration().userContentController();
            controller.removeAllContentRuleLists();
            if !private {
                let rules = ears.rules.borrow();
                let Some(rules) = rules.as_ref() else {
                    return false;
                };
                controller.addContentRuleList(rules);
            }
        }
        ears.private.set(private);
        true
    }

    fn look_at(&self, answer: &WKNavigationResponse) -> bool {
        // SAFETY: getters without conditions.
        let (main, shows, response) = unsafe {
            (
                answer.isForMainFrame(),
                answer.canShowMIMEType(),
                answer.response(),
            )
        };
        if !main {
            return shows;
        }
        if let Some(http) = response.downcast_ref::<NSHTTPURLResponse>() {
            let code = u16::try_from(http.statusCode()).unwrap_or(0);
            self.tell(News::Status(code));
        }
        if !shows {
            let url = response.URL().and_then(|url| url.absoluteString());
            self.tell(match url {
                Some(url) if self.ivars().click.get() => News::Outside(url.to_string()),
                _ => News::Failed("It is a file and no page".to_string()),
            });
        }
        shows
    }

    fn failed(&self, error: &NSError) {
        // What we stopped ourselves, or what a newer load replaced, is no
        // failure: "cancelled" and "frame load interrupted".
        let ours = match (error.domain().to_string().as_str(), error.code()) {
            ("NSURLErrorDomain", code) => code == -999,
            ("WebKitErrorDomain", code) => code == 102,
            _ => false,
        };
        if !ours {
            self.tell(News::Failed(error.localizedDescription().to_string()));
        }
    }
}

/// The first page of an app makes WebKit ask macOS whether the app may use the
/// microphone and the camera, although no page here ever gets them. macOS does
/// not answer while another question of the app is open to the user, such as the
/// one for a folder. So ask the same on a thread that can wait. This shows no
/// question itself.
pub(super) fn ask() {
    #[link(name = "AVFoundation", kind = "framework")]
    extern "C" {
        static AVMediaTypeAudio: &'static NSString;
        static AVMediaTypeVideo: &'static NSString;
    }
    autoreleasepool(|_| {
        // SAFETY: constants of the framework, and a method of the class that
        // takes one of them, on any thread.
        unsafe {
            for kind in [AVMediaTypeAudio, AVMediaTypeVideo] {
                let _: isize =
                    msg_send![class!(AVCaptureDevice), authorizationStatusForMediaType: kind];
            }
        }
    });
}

/// Where cookies go. With `remember` they outlive the app.
pub(super) fn store(remember: bool, main: MainThreadMarker) -> Retained<WKWebsiteDataStore> {
    // SAFETY: calls without conditions, on the main thread.
    unsafe {
        if remember {
            let id = NSUUID::from_bytes(STORE);
            WKWebsiteDataStore::dataStoreForIdentifier(&id, main)
        } else {
            WKWebsiteDataStore::nonPersistentDataStore(main)
        }
    }
}

/// Remove the cookies and all other data of the store.
pub(super) fn forget(store: &WKWebsiteDataStore, done: impl FnOnce() + 'static) {
    let main = MainThreadMarker::new().expect("gpui runs on the main thread");
    let done = Cell::new(Some(done));
    let done = RcBlock::new(move || {
        if let Some(done) = done.take() {
            done();
        }
    });
    // SAFETY: the types come from WebKit itself, on the main thread.
    unsafe {
        let all = WKWebsiteDataStore::allWebsiteDataTypes(main);
        let start = NSDate::distantPast();
        store.removeDataOfTypes_modifiedSince_completionHandler(&all, &start, &done);
    }
}

pub(super) struct Page {
    web: Retained<WKWebView>,
    /// The web view does not keep its delegate.
    delegate: Retained<Delegate>,
}

impl Page {
    pub fn new(
        store: &WKWebsiteDataStore,
        number: u64,
        news: UnboundedSender<(u64, News)>,
        main: MainThreadMarker,
    ) -> Self {
        let delegate = Delegate::new(
            Ears {
                number,
                news,
                private: Cell::new(false),
                click: Cell::new(false),
                rules: RefCell::default(),
            },
            main,
        );
        // SAFETY: calls without conditions, on the main thread. The delegate
        // lives as long as the page.
        let web = unsafe {
            let config = WKWebViewConfiguration::new(main);
            config.setWebsiteDataStore(store);
            config.setMediaTypesRequiringUserActionForPlayback(WKAudiovisualMediaTypes::All);
            config.setAllowsAirPlayForMediaPlayback(false);
            config.setApplicationNameForUserAgent(Some(&NSString::from_str(BROWSER)));
            config
                .preferences()
                .setJavaScriptCanOpenWindowsAutomatically(false);
            let frame = NSRect::new(NSPoint::new(0., 0.), NSSize::new(800., 600.));
            let web =
                WKWebView::initWithFrame_configuration(WKWebView::alloc(main), frame, &config);
            web.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            web.setUIDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            web.setAllowsBackForwardNavigationGestures(true);
            web
        };
        Self { web, delegate }
    }

    /// The rules must be there before a public page loads.
    pub fn protect(&self, rules: Retained<WKContentRuleList>) {
        *self.delegate.ivars().rules.borrow_mut() = Some(rules);
    }

    pub fn load(&self, url: &Url) {
        // The user or a trusted source chose this address, so it may be in the
        // own network. From here on the page itself decides less.
        self.delegate.ivars().private.set(address::is_private(url));
        let Some(url) = NSURL::URLWithString(&NSString::from_str(url.as_str())) else {
            let why = "This is not the address of a website".to_string();
            return self.delegate.tell(News::Failed(why));
        };
        // SAFETY: a call without conditions.
        unsafe { self.web.loadRequest(&NSURLRequest::requestWithURL(&url)) };
    }

    pub fn reload(&self) -> bool {
        // SAFETY: a call without conditions.
        unsafe { self.web.reload() }.is_some()
    }

    /// Before gpui has the view. Later gpui sets the size.
    pub fn resize(&self, size: Size<Pixels>) {
        let size = NSSize::new(f64::from(size.width), f64::from(size.height));
        if size.width > 0. && size.height > 0. {
            self.web.setFrameSize(size);
        }
    }

    pub fn embed(&self, window: &mut Window, cx: &mut App) -> gpui::Result<NativeView> {
        // SAFETY: a live NSView that has no parent: only this function gives it
        // away, and the caller keeps the answer.
        unsafe { NativeView::new(NonNull::from(&*self.web).cast(), window, cx) }
    }

    pub fn look(&self, dark: bool, zoom: f32) {
        // SAFETY: the names are constants of AppKit, and the calls have no
        // conditions.
        unsafe {
            let name = if dark {
                NSAppearanceNameDarkAqua
            } else {
                NSAppearanceNameAqua
            };
            self.web
                .setAppearance(NSAppearance::appearanceNamed(name).as_deref());
            self.web.setPageZoom(f64::from(zoom));
        }
    }

    pub fn quiet(&self, quiet: bool) {
        // SAFETY: the handler may be missing.
        unsafe {
            self.web
                .setAllMediaPlaybackSuspended_completionHandler(quiet, None);
        }
    }

    pub fn address(&self) -> Option<String> {
        // SAFETY: a getter without conditions.
        let url = unsafe { self.web.URL() }?.absoluteString()?;
        Some(url.to_string())
    }

    pub fn is_blank(&self) -> bool {
        self.address().is_none_or(|url| url == "about:blank")
    }

    pub fn steps(&self) -> (bool, bool) {
        // SAFETY: getters without conditions.
        unsafe { (self.web.canGoBack(), self.web.canGoForward()) }
    }

    pub fn title(&self) -> Option<String> {
        // SAFETY: a getter without conditions.
        let title = unsafe { self.web.title() }?.to_string();
        Some(title).filter(|title| !title.is_empty())
    }

    pub fn scroll(&self, by: f32) {
        let script = NSString::from_str(&format!("window.scrollBy(0, {by})"));
        // SAFETY: nobody waits for an answer.
        unsafe {
            self.web.evaluateJavaScript_completionHandler(&script, None);
        }
    }

    pub fn edit(&self, edit: Edit) {
        let web = &*self.web;
        let nobody = None::<&NSObject>;
        // SAFETY: WKWebView has these actions of the Edit menu, each with one
        // sender, which may be missing. Undo is checked first.
        unsafe {
            match edit {
                Edit::SelectAll => msg_send![web, selectAll: nobody],
                Edit::Copy => msg_send![web, copy: nobody],
                Edit::Cut => msg_send![web, cut: nobody],
                Edit::Paste => msg_send![web, paste: nobody],
                Edit::Undo | Edit::Redo => {
                    let responder: &NSResponder = web;
                    if let Some(manager) = responder.undoManager() {
                        match edit {
                            Edit::Undo => manager.undo(),
                            _ => manager.redo(),
                        }
                    }
                }
                Edit::Back => drop(web.goBack()),
                Edit::Forward => drop(web.goForward()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    /// The names in it belong to macOS, and nothing else notices when they are
    /// wrong.
    #[test]
    fn the_question_for_macos_works_on_any_thread() {
        assert!(std::thread::spawn(super::ask).join().is_ok());
    }
}
