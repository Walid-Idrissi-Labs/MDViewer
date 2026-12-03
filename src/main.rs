//! MDViewer: a markdown file, raw in Write mode and rendered in Preview mode.
//!
//! AppKit's document architecture does the file work: New, Open, Save, the "Edited" mark and
//! the prompt before unsaved changes are closed. Each document keeps two views, an NSTextView
//! and a WKWebView, inside a split view that shows either one or both side by side.

mod objc;

use objc::*;
use std::ffi::{CStr, c_void};
use std::ptr::{null, null_mut};

const UTF8: usize = 4; // NSUTF8StringEncoding

/// The rendered body for a markdown text, in GitHub's flavor.
fn body_html(markdown: &str) -> String {
    use pulldown_cmark::{Options, Parser, html};
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS; // front matter stays out of the page
    let mut out = String::new();
    html::push_html(&mut out, Parser::new_ext(markdown, options));
    out
}

/// The whole HTML page for a markdown text. Colors follow light and dark mode.
fn page(markdown: &str) -> String {
    format!("{STYLE}{}", body_html(markdown))
}

/// `s` as a JavaScript double-quoted string literal.
fn js_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

const STYLE: &str = r#"<!doctype html><meta charset="utf-8"><style>
:root { color-scheme: light dark }
body { font: 15px/1.6 -apple-system, sans-serif; max-width: 46em; margin: 0 auto; padding: 1em 2em }
code, pre { font-family: ui-monospace, monospace; font-size: .9em; background: #8882; border-radius: 4px }
code { padding: .1em .3em }
pre { padding: 1em; overflow-x: auto }
pre code { font-size: 1em; padding: 0; background: none }
blockquote { margin-left: 0; padding-left: 1em; border-left: 3px solid #8886; opacity: .8 }
table { border-collapse: collapse }
th, td { border: 1px solid #8886; padding: .3em .7em }
img { max-width: 100% }
.footnote-definition p { display: inline }
</style>
"#;

/// Injected into the preview. It reports the scroll position to native and takes programmatic
/// scrolls back, so the editor and the page can stay together. Markdown content still has no
/// JavaScript: the web view turns content scripts off.
const SCROLL_JS: &str = r#"
(() => {
  let quiet = false;
  window.__mdviewerScrollTo = (fraction) => {
    quiet = true;
    const max = Math.max(0, document.documentElement.scrollHeight - window.innerHeight);
    window.scrollTo(0, Math.max(0, Math.min(1, fraction)) * max);
    setTimeout(() => { quiet = false }, 100);
  };
  window.__mdviewerUpdateBody = (html) => {
    const y = window.scrollY;
    const children = document.body.children;
    let anchorIndex = 0;
    let offset = 0;
    let anchored = false;
    for (let i = 0; i < children.length; i++) {
      const box = children[i].getBoundingClientRect();
      const top = box.top + y;
      if (top + box.height > y + 1) {
        anchorIndex = i;
        offset = y - top;
        anchored = true;
        break;
      }
    }
    quiet = true;
    document.body.innerHTML = html;
    const anchor = document.body.children[anchorIndex];
    if (anchored && anchor) {
      const top = anchor.getBoundingClientRect().top + window.scrollY;
      window.scrollTo(0, Math.max(0, top + offset));
    } else {
      window.scrollTo(0, y);
    }
    setTimeout(() => { quiet = false }, 100);
  };
  let queued = false;
  addEventListener('scroll', () => {
    if (queued) return;
    queued = true;
    requestAnimationFrame(() => {
      queued = false;
      if (quiet) return;
      const max = Math.max(0, document.documentElement.scrollHeight - window.innerHeight);
      window.webkit.messageHandlers.mdviewerSync.postMessage(max ? window.scrollY / max : 0);
    });
  }, { passive: true });
})();
"#;

/// NSDocument -readFromData:ofType:error:, before the window exists: holds the text for it.
extern "C" fn read_file(doc: Id, _: Sel, data: Id, _: Id, error: *mut Id) -> bool {
    unsafe {
        let text: Id = send0(send2(send0(class(c"NSString"), c"alloc"), c"initWithData:encoding:", data, UTF8), c"autorelease");
        if text.is_null() {
            // Not UTF-8: AppKit says the file can't be opened, and nothing is changed.
            if !error.is_null() {
                *error = send3(class(c"NSError"), c"errorWithDomain:code:userInfo:", ns("NSCocoaErrorDomain"), 261isize, null_mut::<c_void>()); // NSFileReadInapplicableStringEncodingError
            }
            return false;
        }
        // shortcut: a revert would read into this and leave the window showing the old text,
        // which a save would then write back; refresh the editor here before adding File > Revert.
        keep(doc, c"text", text);
        true
    }
}

/// NSDocument -dataOfType:error:, to save: the editor's text as UTF-8.
extern "C" fn file_data(doc: Id, _: Sel, _: Id, _: *mut Id) -> Id {
    unsafe { send1(send0(text_view(doc), c"string"), c"dataUsingEncoding:", UTF8) }
}

fn text_view(doc: Id) -> Id {
    unsafe { send0(kept(doc, c"editor"), c"documentView") }
}

/// The editor's font, at `zoom` times its usual size.
fn editor_font(zoom: f64) -> Id {
    unsafe { send2(class(c"NSFont"), c"monospacedSystemFontOfSize:weight:", 13.0 * zoom, 0.0f64) }
}

/// NSDocument -makeWindowControllers: one window, showing an opened file rendered and a new
/// one ready to write.
extern "C" fn make_window(doc: Id, _: Sel) {
    unsafe {
        let editor: Id = send0(class(c"NSTextView"), c"scrollableTextView");
        let text: Id = send0(editor, c"documentView");
        send1::<bool, ()>(text, c"setRichText:", false);
        send1::<bool, ()>(text, c"setAllowsUndo:", true); // into the document's undo manager, which is how it knows it was edited
        let opened = kept(doc, c"text");
        if !opened.is_null() {
            send1::<Id, ()>(text, c"setString:", opened);
        }
        send1::<Id, ()>(text, c"setFont:", editor_font(1.0));
        send1::<Id, ()>(text, c"setDelegate:", doc); // textDidChange: refreshes a split preview
        keep(doc, c"editor", editor);
        let clip: Id = send0(editor, c"contentView");
        send1::<bool, ()>(clip, c"setPostsBoundsChangedNotifications:", true);
        send4::<Id, Sel, Id, Id, ()>(send0(class(c"NSNotificationCenter"), c"defaultCenter"), c"addObserver:selector:name:object:", doc, sel(c"splitScrolled:"), ns("NSViewBoundsDidChangeNotification"), clip);

        let scripts: Id = send0(send0(class(c"WKUserContentController"), c"alloc"), c"init");
        let script: Id = send3(send0(class(c"WKUserScript"), c"alloc"), c"initWithSource:injectionTime:forMainFrameOnly:", ns(SCROLL_JS), 1isize, true); // at document end
        send1::<Id, ()>(scripts, c"addUserScript:", script);
        send0::<()>(script, c"release");
        send2::<Id, Id, ()>(scripts, c"addScriptMessageHandler:name:", app_actions(), ns("mdviewerSync"));

        let config: Id = send0(send0(send0(class(c"WKWebViewConfiguration"), c"alloc"), c"init"), c"autorelease");
        send1::<bool, ()>(send0(config, c"defaultWebpagePreferences"), c"setAllowsContentJavaScript:", false); // a markdown file can carry scripts
        let files: Id = send0(send0(send0(class(c"MDViewerFiles"), c"alloc"), c"init"), c"autorelease");
        send2::<Id, Id, ()>(config, c"setURLSchemeHandler:forURLScheme:", files, ns("mdviewer"));
        send1::<Id, ()>(config, c"setUserContentController:", scripts);
        send0::<()>(scripts, c"release");
        let preview: Id = send2(send0(class(c"WKWebView"), c"alloc"), c"initWithFrame:configuration:", Rect::default(), config);
        send1::<Id, ()>(preview, c"setNavigationDelegate:", doc);
        keep(doc, c"preview", preview);
        keep_unretained(preview, c"doc", doc); // the JS scroll message walks back to us
        send0::<()>(preview, c"release");

        // Both panes stay in the split view: Write and Preview hide the other one, so the
        // divider keeps the place the user dragged it to.
        let split: Id = send1(send0(class(c"MDViewerSplit"), c"alloc"), c"initWithFrame:", Rect::default());
        send1::<bool, ()>(split, c"setVertical:", true);
        send1::<isize, ()>(split, c"setDividerStyle:", 1); // thick: the system draws the handle dot
        send1::<Id, ()>(split, c"addArrangedSubview:", editor);
        send1::<Id, ()>(split, c"addArrangedSubview:", preview);
        // InVisibleRect: the area follows the split view as the window resizes.
        let area: Id = send4(send0(class(c"NSTrackingArea"), c"alloc"), c"initWithRect:options:owner:userInfo:", Rect::default(), 0x123usize, split, null_mut::<c_void>()); // entered/exited, moved, in key window, in visible rect
        send1::<Id, ()>(split, c"addTrackingArea:", area);
        send0::<()>(area, c"release");
        keep(doc, c"split", split);
        send0::<()>(split, c"release");

        let labels = [ns("Write"), ns(""), ns("Preview")];
        let labels: Id = send2(class(c"NSArray"), c"arrayWithObjects:count:", labels.as_ptr(), labels.len());
        // Select-one; with no target the action goes up the responder chain to the document.
        let modes: Id = send4(class(c"NSSegmentedControl"), c"segmentedControlWithLabels:trackingMode:target:action:", labels, 0usize, null_mut::<c_void>(), sel(c"switchMode:"));
        let icon: Id = send2(class(c"NSImage"), c"imageWithSystemSymbolName:accessibilityDescription:", ns("rectangle.split.2x1"), ns("Split view"));
        send2::<Id, isize, ()>(modes, c"setImage:forSegment:", icon, 1);
        send2::<f64, isize, ()>(modes, c"setWidth:forSegment:", 30.0, 1);
        send2::<Id, isize, ()>(modes, c"setToolTip:forSegment:", ns("Split view"), 1);
        keep(doc, c"modes", modes);

        // The sun/moon light-mode button sits beside the mode switch, in a stack view whose
        // insets keep both a little away from the window's corner.
        let actions = app_actions();
        let toggle: Id = send0(send0(class(c"NSButton"), c"alloc"), c"init");
        send1::<bool, ()>(toggle, c"setBordered:", false);
        send1::<isize, ()>(toggle, c"setImagePosition:", 1); // NSImageOnly
        send1::<Id, ()>(toggle, c"setTarget:", actions);
        send1::<*const c_void, ()>(toggle, c"setAction:", sel(c"toggleAppearance:"));
        set_light_button(toggle, !is_dark());
        // shortcut: a closed window's button stays in this list until quit; harmless, it is
        // a small view and the list is only read on a toggle.
        send1::<Id, ()>(kept(actions, c"lights"), c"addObject:", toggle);
        send0::<()>(toggle, c"release");
        let views = [modes, toggle];
        let views: Id = send2(class(c"NSArray"), c"arrayWithObjects:count:", views.as_ptr(), views.len());
        let stack: Id = send1(class(c"NSStackView"), c"stackViewWithViews:", views);
        send1::<isize, ()>(stack, c"setOrientation:", 0); // horizontal
        send1::<f64, ()>(stack, c"setSpacing:", 8.0);
        send1::<EdgeInsets, ()>(stack, c"setEdgeInsets:", EdgeInsets { top: 2.0, left: 4.0, bottom: 2.0, right: 10.0 });
        send0::<()>(stack, c"layoutSubtreeIfNeeded");
        send1::<Size, ()>(stack, c"setFrameSize:", send0::<Size>(stack, c"fittingSize"));

        let accessory: Id = send0(send0(send0(class(c"NSTitlebarAccessoryViewController"), c"alloc"), c"init"), c"autorelease");
        send1::<Id, ()>(accessory, c"setView:", stack);
        send1::<isize, ()>(accessory, c"setLayoutAttribute:", 2); // NSLayoutAttributeRight

        let frame = Rect { x: 0.0, y: 0.0, w: 760.0, h: 640.0 };
        // Titled, closable, miniaturizable and resizable; buffered.
        let window: Id = send4(send0(class(c"MDViewerWindow"), c"alloc"), c"initWithContentRect:styleMask:backing:defer:", frame, 15usize, 2usize, false);
        send1::<bool, ()>(window, c"setReleasedWhenClosed:", false); // the window controller frees it
        send1::<Id, ()>(window, c"addTitlebarAccessoryViewController:", accessory);
        send0::<()>(window, c"center");
        let controller: Id = send1(send0(class(c"NSWindowController"), c"alloc"), c"initWithWindow:", window);
        send0::<()>(window, c"release");
        send1::<Id, ()>(doc, c"addWindowController:", controller);
        send0::<()>(controller, c"release");
        show_mode(doc, if opened.is_null() { 0 } else { 2 });
    }
}

/// Loads the editor's text into the preview web view.
fn load_preview(doc: Id) {
    unsafe {
        keep(doc, c"previewReady", null_mut());
        let web = kept(doc, c"preview");
        let html = page(&string(send0(text_view(doc), c"string")));
        // Relative paths, such as images next to the file, resolve to "mdviewer:" URLs that
        // `serve` answers: WebKit's sandbox can't read the folder of a page made from a string.
        let folder = string(send0(send0(send0(doc, c"fileURL"), c"URLByDeletingLastPathComponent"), c"absoluteString"));
        let base: Id = if folder.is_empty() { null_mut() } else { send1(class(c"NSURL"), c"URLWithString:", ns(&folder.replacen("file:", "mdviewer:", 1))) };
        send2::<Id, Id, Id>(web, c"loadHTMLString:baseURL:", ns(&html), base);
    }
}

/// Updates a loaded preview in place: no navigation, no blank frame, and the scroll is set in
/// the same JavaScript turn as the new body, so the page never paints at the top first.
fn refresh_preview(doc: Id) {
    unsafe {
        if kept(doc, c"previewReady").is_null() {
            return load_preview(doc);
        }
        let body = body_html(&string(send0(text_view(doc), c"string")));
        let js = format!("window.__mdviewerUpdateBody({})", js_string(&body));
        send2::<Id, Id, ()>(kept(doc, c"preview"), c"evaluateJavaScript:completionHandler:", ns(&js), null_mut::<c_void>());
    }
}

/// Puts the editor (0), the rendered text (2), or both side by side (1) in the window.
fn show_mode(doc: Id, mode: isize) {
    unsafe {
        keep(doc, c"typing", null_mut());
        send1::<isize, ()>(kept(doc, c"modes"), c"setSelectedSegment:", mode);
        if mode != 0 {
            load_preview(doc);
        }
        let split = kept(doc, c"split");
        send1::<bool, ()>(kept(doc, c"editor"), c"setHidden:", mode == 2);
        send1::<bool, ()>(kept(doc, c"preview"), c"setHidden:", mode == 0);
        let window: Id = send0(doc, c"windowForSheet");
        send1::<Id, ()>(window, c"setContentView:", split);
        send0::<()>(split, c"adjustSubviews");
        // The first split starts centred; later ones keep where the divider was dragged.
        if mode == 1 && kept(doc, c"splitCentred").is_null() {
            let bounds: Rect = send0(split, c"bounds");
            if bounds.w > 0.0 {
                send2::<f64, isize, ()>(split, c"setPosition:ofDividerAtIndex:", bounds.w / 2.0, 0);
                keep(doc, c"splitCentred", ns("1"));
            }
        }
        if mode == 0 {
            send1::<Id, bool>(window, c"makeFirstResponder:", text_view(doc));
        }
    }
}

/// NSTextViewDelegate: keeps a visible split preview in step with the editor.
/// A burst of keystrokes becomes one update, so the page does not redraw on every key.
extern "C" fn text_changed(doc: Id, _: Sel, _: Id) {
    unsafe {
        if send0::<isize>(kept(doc, c"modes"), c"selectedSegment") != 1 {
            return;
        }
        send3::<Id, Sel, Id, ()>(class(c"NSObject"), c"cancelPreviousPerformRequestsWithTarget:selector:object:", doc, sel(c"updatePreview:"), null_mut::<c_void>());
        send3::<Sel, Id, f64, ()>(doc, c"performSelector:withObject:afterDelay:", sel(c"updatePreview:"), null_mut::<c_void>(), 0.15);
    }
}

/// NSTextViewDelegate: the text is about to change, so the scroll the editor may do to keep
/// the caret visible is not a user scroll and must not move the preview.
extern "C" fn should_change_text(doc: Id, _: Sel, _: Id, _: Range, _: Id) -> bool {
    unsafe {
        if send0::<isize>(kept(doc, c"modes"), c"selectedSegment") == 1 {
            keep(doc, c"typing", ns("1"));
        }
    }
    true
}

/// NSTextViewDelegate -updatePreview:, after the typing pause: refresh the rendered body.
extern "C" fn update_preview(doc: Id, _: Sel, _: Id) {
    unsafe {
        if send0::<isize>(kept(doc, c"modes"), c"selectedSegment") == 1 {
            refresh_preview(doc);
        }
        keep(doc, c"typing", null_mut());
    }
}

/// A scroll position as the 0..1 fraction of the scrollable range, anchored at the top.
/// The top stays at 0 and the bottom at 1 whatever the window height is.
fn scroll_fraction(offset: f64, content: f64, viewport: f64) -> f64 {
    (offset / (content - viewport).max(1.0)).clamp(0.0, 1.0)
}

fn editor_clip(doc: Id) -> Id {
    unsafe { send0(kept(doc, c"editor"), c"contentView") }
}

fn editor_fraction(doc: Id) -> f64 {
    unsafe {
        let bounds: Rect = send0(editor_clip(doc), c"bounds");
        let content: Rect = send0(send0(kept(doc, c"editor"), c"documentView"), c"frame");
        scroll_fraction(bounds.y, content.h, bounds.h)
    }
}

fn set_editor_scroll(doc: Id, fraction: f64) {
    unsafe {
        let clip = editor_clip(doc);
        let bounds: Rect = send0(clip, c"bounds");
        let content: Rect = send0(send0(kept(doc, c"editor"), c"documentView"), c"frame");
        let offset = fraction.clamp(0.0, 1.0) * (content.h - bounds.h).max(0.0);
        if (bounds.y - offset).abs() < 0.5 {
            return; // already there: stops the two panes echoing each other
        }
        keep(doc, c"syncing", ns("1"));
        send1::<Point, ()>(clip, c"scrollToPoint:", Point { x: bounds.x, y: offset });
        send1::<Id, ()>(kept(doc, c"editor"), c"reflectScrolledClipView:", clip);
        keep(doc, c"syncing", null_mut());
    }
}

fn set_web_scroll(doc: Id, fraction: f64) {
    unsafe {
        let js = format!("window.__mdviewerScrollTo && window.__mdviewerScrollTo({})", fraction.clamp(0.0, 1.0));
        send2::<Id, Id, ()>(kept(doc, c"preview"), c"evaluateJavaScript:completionHandler:", ns(&js), null_mut::<c_void>());
    }
}

/// The editor's clip view moved, so move the preview unless this is our own programmatic scroll
/// or the editor is only scrolling to keep the caret in view while typing.
extern "C" fn split_scrolled(doc: Id, _: Sel, _: Id) {
    unsafe {
        if !kept(doc, c"syncing").is_null() || !kept(doc, c"typing").is_null() || send0::<isize>(kept(doc, c"modes"), c"selectedSegment") != 1 {
            return;
        }
        set_web_scroll(doc, editor_fraction(doc));
    }
}

/// WKNavigationDelegate: after a preview reload, put the page back where the editor is instead
/// of leaving it at the top.
extern "C" fn finish_navigation(doc: Id, _: Sel, _: Id, _: Id) {
    unsafe {
        if send0::<isize>(kept(doc, c"modes"), c"selectedSegment") != 0 {
            keep(doc, c"previewReady", ns("1"));
            set_web_scroll(doc, editor_fraction(doc));
        }
    }
}

/// WKScriptMessageHandler: the preview scrolled, so move the editor to the same place.
extern "C" fn sync_message(_: Id, _: Sel, _: Id, message: Id) {
    unsafe {
        let doc = kept(send0(message, c"webView"), c"doc");
        if doc.is_null() || send0::<isize>(kept(doc, c"modes"), c"selectedSegment") != 1 {
            return;
        }
        let fraction: f64 = send0(send0(message, c"body"), c"doubleValue");
        set_editor_scroll(doc, fraction);
    }
}

/// NSView -drawDividerInRect: for MDViewerSplit: the system divider, plus an accent grip
/// while the pointer is over the divider.
extern "C" fn draw_divider(view: Id, _: Sel, rect: Rect) {
    unsafe {
        send_super1::<Rect, ()>(&Super { receiver: view, superclass: class(c"NSSplitView") }, c"drawDividerInRect:", rect);
        if kept(view, c"hover").is_null() {
            return;
        }
        let width = rect.w.min(4.0).max(2.0);
        let height = 36.0f64.min(rect.h - 8.0);
        if height <= 0.0 {
            return;
        }
        let grip = Rect { x: rect.x + (rect.w - width) / 2.0, y: rect.y + (rect.h - height) / 2.0, w: width, h: height };
        let path: Id = send3(class(c"NSBezierPath"), c"bezierPathWithRoundedRect:xRadius:yRadius:", grip, width / 2.0, width / 2.0);
        send0::<()>(send0(class(c"NSColor"), c"controlAccentColor"), c"setFill");
        send0::<()>(path, c"fill");
    }
}

fn set_hover(split: Id, over: bool) {
    unsafe {
        if kept(split, c"hover").is_null() == !over {
            return;
        }
        keep(split, c"hover", if over { ns("1") } else { null_mut() });
        send1::<bool, ()>(split, c"setNeedsDisplay:", true);
    }
}

/// NSView -mouseMoved: on MDViewerSplit. Only the divider counts, with a forgiving margin.
extern "C" fn split_mouse_moved(view: Id, _: Sel, event: Id) {
    unsafe {
        let views: Id = send0(view, c"subviews");
        if send0::<usize>(views, c"count") < 2 {
            return set_hover(view, false);
        }
        let left: Id = send1(views, c"objectAtIndex:", 0usize);
        let right: Id = send1(views, c"objectAtIndex:", 1usize);
        if send0::<bool>(left, c"isHidden") || send0::<bool>(right, c"isHidden") {
            return set_hover(view, false);
        }
        let point: Point = send0(event, c"locationInWindow");
        let local: Point = send2(view, c"convertPoint:fromView:", point, null_mut::<c_void>());
        let left_frame: Rect = send0(left, c"frame");
        let right_frame: Rect = send0(right, c"frame");
        let divider = (left_frame.x + left_frame.w + right_frame.x) / 2.0;
        set_hover(view, (local.x - divider).abs() <= 8.0);
    }
}

/// NSView -mouseExited: on MDViewerSplit.
extern "C" fn split_mouse_exited(view: Id, _: Sel, _: Id) {
    set_hover(view, false);
}

/// NSEdgeInsets, laid out like NSSize's four CGFloat fields.
#[repr(C)]
struct EdgeInsets {
    top: f64,
    left: f64,
    bottom: f64,
    right: f64,
}

fn is_dark() -> bool {
    unsafe {
        let app = send0(class(c"NSApplication"), c"sharedApplication");
        string(send0(send0(app, c"effectiveAppearance"), c"name")).contains("Dark")
    }
}

/// Applies `dark` to every window of the app, previews included.
fn apply_appearance(dark: bool) {
    let name = if dark { "NSAppearanceNameDarkAqua" } else { "NSAppearanceNameAqua" };
    unsafe {
        let appearance: Id = send1(class(c"NSAppearance"), c"appearanceNamed:", ns(name));
        send1::<Id, ()>(send0(class(c"NSApplication"), c"sharedApplication"), c"setAppearance:", appearance);
    }
}

fn app_actions() -> Id {
    unsafe {
        let app = send0(class(c"NSApplication"), c"sharedApplication");
        let actions = kept(app, c"actions");
        if actions.is_null() {
            let actions: Id = send0(send0(class(c"MDViewerActions"), c"alloc"), c"init");
            keep(app, c"actions", actions);
            send0::<()>(actions, c"release");
            let lights: Id = send0(send0(class(c"NSMutableArray"), c"alloc"), c"init");
            keep(actions, c"lights", lights);
            send0::<()>(lights, c"release");
            return actions;
        }
        actions
    }
}

/// A sun for light mode and a moon for dark, from SF Symbols: no image file to ship.
fn set_light_button(button: Id, light: bool) {
    unsafe {
        let symbol = ns(if light { "sun.max" } else { "moon" });
        let image: Id = send2(class(c"NSImage"), c"imageWithSystemSymbolName:accessibilityDescription:", symbol, ns(if light { "Light mode" } else { "Dark mode" }));
        send1::<Id, ()>(button, c"setImage:", image);
        send1::<Id, ()>(button, c"setToolTip:", ns(if light { "Switch to dark mode" } else { "Switch to light mode" }));
    }
}

/// The app menu's Light Mode item and the buttons: all show the same state.
extern "C" fn toggle_appearance(actions: Id, _: Sel, _: Id) {
    let dark = !is_dark();
    apply_appearance(dark);
    unsafe {
        send1::<isize, ()>(kept(actions, c"lightItem"), c"setState:", (!dark) as isize);
        let lights = kept(actions, c"lights");
        for i in 0..send0::<usize>(lights, c"count") {
            set_light_button(send1(lights, c"objectAtIndex:", i), !dark);
        }
    }
}

/// The close button already shows a dot for unsaved changes; the title gets a "* " too.
extern "C" fn window_set_edited(window: Id, _: Sel, edited: bool) {
    unsafe {
        send_super1::<bool, ()>(&Super { receiver: window, superclass: class(c"NSWindow") }, c"setDocumentEdited:", edited);
        let title = string(send0(window, c"title"));
        let name = title.strip_prefix("* ").unwrap_or(&title);
        let marked = if edited { format!("* {name}") } else { name.to_string() };
        // shortcut: renaming an edited document from the title bar clears the star until the
        // next edit; a setTitle: override would keep it.
        send1::<Id, ()>(window, c"setTitle:", ns(&marked));
    }
}

/// The Write/Split/Preview switch, and the View menu's items, whose tags are 0, 1 and 2.
extern "C" fn switch_mode(doc: Id, _: Sel, sender: Id) {
    let modes = kept(doc, c"modes");
    let mode: isize = unsafe { if sender == modes { send0(modes, c"selectedSegment") } else { send0(sender, c"tag") } };
    show_mode(doc, mode);
}

/// One step in (1) or out (-1) from `zoom`, by tenths from 50% to 300%; step 0 is actual size.
fn next_zoom(zoom: f64, step: isize) -> f64 {
    if step == 0 { 1.0 } else { ((zoom * 10.0).round() + step as f64).clamp(5.0, 30.0) / 10.0 }
}

/// View > Zoom In, Zoom Out and Actual Size, whose tags are 1, -1 and 0: the text of both
/// modes. The web view's page zoom holds the level, so each window has its own.
extern "C" fn zoom_text(doc: Id, _: Sel, sender: Id) {
    unsafe {
        let web = kept(doc, c"preview");
        let zoom = next_zoom(send0(web, c"pageZoom"), send0(sender, c"tag"));
        send1::<f64, ()>(web, c"setPageZoom:", zoom);
        send1::<Id, ()>(text_view(doc), c"setFont:", editor_font(zoom));
    }
}

/// WKNavigationDelegate: the preview shows only the page made for it. A click on a web or
/// mail link opens it in its usual app, one on a footnote moves within the page, and anything
/// else (other links, redirects, web frames) is refused.
extern "C" fn navigate(_: Id, _: Sel, web: Id, action: Id, decide: *mut Block) {
    unsafe {
        let url: Id = send0(send0(action, c"request"), c"URL");
        let scheme = string(send0(url, c"scheme")).to_ascii_lowercase();
        let allow = if send0::<isize>(action, c"navigationType") == 0 {
            // WKNavigationTypeLinkActivated
            if matches!(scheme.as_str(), "http" | "https" | "mailto") {
                send1::<Id, bool>(send0(class(c"NSWorkspace"), c"sharedWorkspace"), c"openURL:", url);
            }
            let here = string(send0(send0(web, c"URL"), c"absoluteString"));
            string(send0(url, c"absoluteString")).starts_with(&(here + "#"))
        } else {
            scheme == "about" || scheme == "mdviewer"
        };
        ((*decide).invoke)(decide, allow as isize); // WKNavigationActionPolicyCancel or Allow
    }
}

/// WKURLSchemeHandler -webView:startURLSchemeTask: for the preview's "mdviewer:" URLs: the
/// file at the URL's path.
extern "C" fn serve(_: Id, _: Sel, _: Id, task: Id) {
    unsafe {
        let url: Id = send0(send0(task, c"request"), c"URL");
        let data: Id = send1(class(c"NSData"), c"dataWithContentsOfFile:", send0::<Id>(url, c"path"));
        if data.is_null() {
            let error: Id = send3(class(c"NSError"), c"errorWithDomain:code:userInfo:", ns("NSCocoaErrorDomain"), 260isize, null_mut::<c_void>()); // NSFileReadNoSuchFileError
            return send1(task, c"didFailWithError:", error);
        }
        // No MIME type: WebKit tells images apart by their content.
        let response: Id = send4(send0(class(c"NSURLResponse"), c"alloc"), c"initWithURL:MIMEType:expectedContentLength:textEncodingName:", url, null_mut::<c_void>(), send0::<isize>(data, c"length"), null_mut::<c_void>());
        send1::<Id, ()>(task, c"didReceiveResponse:", send0::<Id>(response, c"autorelease"));
        send1::<Id, ()>(task, c"didReceiveData:", data);
        send0::<()>(task, c"didFinish");
    }
}

/// WKURLSchemeHandler -webView:stopURLSchemeTask:. `serve` finishes before returning, so
/// there is never anything to stop.
extern "C" fn stop(_: Id, _: Sel, _: Id, _: Id) {}

fn item(menu: Id, title: &str, action: &CStr, key: &str) -> Id {
    unsafe { send3(menu, c"addItemWithTitle:action:keyEquivalent:", ns(title), sel(action), ns(key)) }
}

fn submenu(bar: Id, title: &str) -> Id {
    unsafe {
        let menu: Id = send1(send0(class(c"NSMenu"), c"alloc"), c"initWithTitle:", ns(title));
        let holder: Id = send3(bar, c"addItemWithTitle:action:keyEquivalent:", ns(title), null::<c_void>(), ns(""));
        send1::<Id, ()>(holder, c"setSubmenu:", menu);
        menu
    }
}

/// Every action goes up the responder chain to what handles it: the text view (Edit), the
/// document (Save, View), the app and its document controller (Quit, New, Open).
fn menu_bar(actions: Id) -> Id {
    let bar: Id = unsafe { send1(send0(class(c"NSMenu"), c"alloc"), c"initWithTitle:", ns("")) };
    let app = submenu(bar, "MDViewer");
    let light = item(app, "Light Mode", c"toggleAppearance:", "");
    unsafe {
        send1::<Id, ()>(light, c"setTarget:", actions);
        send1::<isize, ()>(light, c"setState:", (!is_dark()) as isize);
        send1::<Id, ()>(app, c"addItem:", send0::<Id>(class(c"NSMenuItem"), c"separatorItem"));
    }
    keep(actions, c"lightItem", light);
    item(app, "Quit MDViewer", c"terminate:", "q");
    let file = submenu(bar, "File");
    item(file, "New", c"newDocument:", "n");
    item(file, "Open…", c"openDocument:", "o");
    item(file, "Close", c"performClose:", "w");
    item(file, "Save…", c"saveDocument:", "s");
    item(file, "Save As…", c"saveDocumentAs:", "S"); // capital S shows as ⇧⌘S
    let edit = submenu(bar, "Edit");
    item(edit, "Undo", c"undo:", "z");
    item(edit, "Redo", c"redo:", "Z");
    item(edit, "Cut", c"cut:", "x");
    item(edit, "Copy", c"copy:", "c");
    item(edit, "Paste", c"paste:", "v");
    item(edit, "Select All", c"selectAll:", "a");
    let view = submenu(bar, "View");
    item(view, "Write", c"switchMode:", "1");
    unsafe { send1::<isize, ()>(item(view, "Split", c"switchMode:", "2"), c"setTag:", 1) };
    unsafe { send1::<isize, ()>(item(view, "Preview", c"switchMode:", "3"), c"setTag:", 2) };
    unsafe { send1::<Id, ()>(view, c"addItem:", send0::<Id>(class(c"NSMenuItem"), c"separatorItem")) };
    // zoomText:, as zoom: is the window's green button.
    unsafe { send1::<isize, ()>(item(view, "Zoom In", c"zoomText:", "+"), c"setTag:", 1) };
    unsafe { send1::<isize, ()>(item(view, "Zoom Out", c"zoomText:", "-"), c"setTag:", -1) };
    item(view, "Actual Size", c"zoomText:", "0");
    bar
}

fn main() {
    unsafe {
        let pool = objc_autoreleasePoolPush();
        // Raw markdown stays as typed: smart quotes and dashes would break code, tables and
        // `---`. These are this app's own settings, not the system's.
        let defaults: Id = send0(class(c"NSUserDefaults"), c"standardUserDefaults");
        for key in [
            "NSAutomaticQuoteSubstitutionEnabled",
            "NSAutomaticDashSubstitutionEnabled",
            "NSAutomaticSpellingCorrectionEnabled",
            "NSAutomaticCapitalizationEnabled",
            "NSAutomaticPeriodSubstitutionEnabled",
        ] {
            send2::<bool, Id, ()>(defaults, c"setBool:forKey:", false, ns(key));
        }
        // Info.plist names this class for markdown files, so AppKit makes one per open file.
        subclass(
            c"NSDocument",
            c"MDViewerDocument",
            &[
                (c"readFromData:ofType:error:", read_file as *const c_void, c"B@:@@^@"),
                (c"dataOfType:error:", file_data as *const c_void, c"@@:@^@"),
                (c"makeWindowControllers", make_window as *const c_void, c"v@:"),
                (c"switchMode:", switch_mode as *const c_void, c"v@:@"),
                (c"textDidChange:", text_changed as *const c_void, c"v@:@"),
                (c"textView:shouldChangeTextInRange:replacementString:", should_change_text as *const c_void, c"B@:@{_NSRange=QQ}@"),
                (c"updatePreview:", update_preview as *const c_void, c"v@:@"),
                (c"splitScrolled:", split_scrolled as *const c_void, c"v@:@"),
                (c"zoomText:", zoom_text as *const c_void, c"v@:@"),
                (c"webView:decidePolicyForNavigationAction:decisionHandler:", navigate as *const c_void, c"v@:@@@?"),
                (c"webView:didFinishNavigation:", finish_navigation as *const c_void, c"v@:@@"),
            ],
        );
        subclass(
            c"NSWindow",
            c"MDViewerWindow",
            &[(c"setDocumentEdited:", window_set_edited as *const c_void, c"v@:B")],
        );
        subclass(
            c"NSSplitView",
            c"MDViewerSplit",
            &[
                (c"drawDividerInRect:", draw_divider as *const c_void, c"v@:{CGRect={CGPoint=dd}{CGSize=dd}}"),
                (c"mouseMoved:", split_mouse_moved as *const c_void, c"v@:@"),
                (c"mouseExited:", split_mouse_exited as *const c_void, c"v@:@"),
            ],
        );
        subclass(
            c"NSObject",
            c"MDViewerActions",
            &[
                (c"toggleAppearance:", toggle_appearance as *const c_void, c"v@:@"),
                (c"userContentController:didReceiveScriptMessage:", sync_message as *const c_void, c"v@:@@"),
            ],
        );
        // Its own class: the web view keeps its scheme handler, and a document there would never be freed.
        subclass(
            c"NSObject",
            c"MDViewerFiles",
            &[
                (c"webView:startURLSchemeTask:", serve as *const c_void, c"v@:@@"),
                (c"webView:stopURLSchemeTask:", stop as *const c_void, c"v@:@@"),
            ],
        );
        let app: Id = send0(class(c"NSApplication"), c"sharedApplication");
        send1::<Id, ()>(app, c"setMainMenu:", menu_bar(app_actions()));
        objc_autoreleasePoolPop(pool);
        send0::<()>(app, c"run");
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn renders_github_markdown_without_front_matter() {
        let html = super::page("---\ntitle: hidden\n---\n# Title\n\n| a |\n|---|\n| b |\n\n- [x] done\n\n~~gone~~\n");
        for part in ["<h1>Title</h1>", "<td>b</td>", "type=\"checkbox\"", "<del>gone</del>"] {
            assert!(html.contains(part), "{part} missing from {html}");
        }
        assert!(!html.contains("hidden"));
    }

    #[test]
    fn zoom_steps_by_tenths_within_bounds() {
        use super::next_zoom;
        assert_eq!(next_zoom(1.0, 1), 1.1);
        assert_eq!(next_zoom(next_zoom(1.0, 1), -1), 1.0); // no drift
        assert_eq!(next_zoom(1.100000023841858, 1), 1.2); // a level read back with float error
        assert_eq!(next_zoom(3.0, 1), 3.0);
        assert_eq!(next_zoom(0.5, -1), 0.5);
        assert_eq!(next_zoom(2.4, 0), 1.0);
    }

    #[test]
    fn scroll_fraction_is_top_anchored_at_any_window_size() {
        use super::scroll_fraction;
        // Top and bottom line up whatever the viewport height is, so resizing does not
        // move the anchor.
        assert_eq!(scroll_fraction(0.0, 2000.0, 500.0), 0.0);
        assert_eq!(scroll_fraction(1500.0, 2000.0, 500.0), 1.0);
        assert_eq!(scroll_fraction(750.0, 2000.0, 500.0), 0.5);
        assert_eq!(scroll_fraction(0.0, 2000.0, 900.0), 0.0);
        assert_eq!(scroll_fraction(1100.0, 2000.0, 900.0), 1.0);
        // 40% through the scrollable range stays 40% at either height.
        assert!((scroll_fraction(600.0, 2000.0, 500.0) - 0.4).abs() < 1e-9);
        assert!((scroll_fraction(440.0, 2000.0, 900.0) - 0.4).abs() < 1e-9);
        // A document shorter than the window has nowhere to scroll.
        assert_eq!(scroll_fraction(0.0, 200.0, 500.0), 0.0);
    }

    #[test]
    fn js_string_escapes_for_a_script_literal() {
        use super::js_string;
        assert_eq!(js_string("a\"b\\c\nd"), "\"a\\\"b\\\\c\\nd\"");
        assert_eq!(js_string("\u{2028}\u{2029}"), "\"\\u2028\\u2029\"");
        assert_eq!(js_string("\u{1}"), "\"\\u0001\"");
    }
}
