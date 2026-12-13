// An HTML email inside its conversation card.
//
// The page comes from the core (crates/nightpost-ffi/src/reader.rs): tracking
// pixels stripped, a strict Content Security Policy, nothing remote until
// "Load images". The web view runs no JavaScript from the email; the app's
// own measuring scripts still run (WebKit allows the app's scripts with
// content JavaScript off). Quoted earlier messages come folded in a
// <details> (nightpost_core::quotes), which opens without any script. Links leave the page: web links open in Safari,
// mailto: links open the composer. Pictures sent inside the email (cid:)
// are fetched through the core. In dark mode (unless "Match emails to dark
// mode" is off) the email takes the card's colours, and the desktop's
// recolouring script, from the core, darkens what the email sets itself.

import SwiftUI
import WebKit

struct MessageBodyView: View {
    @Environment(MailModel.self) private var model
    @Environment(\.colorScheme) private var scheme
    @AppStorage(Appearance.darkEmailsKey) private var darkEmails = true
    let message: MessageInfo
    @State private var page: MessagePage?
    @State private var remote = false
    @State private var height: CGFloat = 80

    private var dark: Bool { scheme == .dark && darkEmails }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if let page {
                if page.remoteHidden || !page.trackers.isEmpty {
                    PrivacyBanner(page: page) { remote = true }
                }
                HTMLView(model: model, html: page.html, recolor: page.recolorScript, messageId: message.id, height: $height)
                    // A new web view when the colours change: its scripts are set when it's made.
                    .id(page.recolorScript != nil)
                    .frame(height: height)
                    .clipShape(RoundedRectangle(cornerRadius: 8))
            } else {
                ProgressView().frame(maxWidth: .infinity, minHeight: 60)
            }
        }
        .task(id: PageKey(remote: remote, dark: dark)) {
            page = await model.messagePage(message.id, remote: remote, dark: dark ? Self.cardColours : nil)
        }
    }

    private struct PageKey: Equatable {
        let remote: Bool
        let dark: Bool
    }

    /// The conversation card's dark colours (`.background.secondary`, the
    /// label colour, the link colour), for the core.
    static var cardColours: EmailColours {
        let dark = UITraitCollection(userInterfaceStyle: .dark)
        return EmailColours(background: UIColor.secondarySystemBackground.hex(dark), text: UIColor.label.hex(dark), link: UIColor.link.hex(dark))
    }
}

extension UIColor {
    /// `#rrggbb` as it looks with `traits`.
    func hex(_ traits: UITraitCollection) -> String {
        var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
        resolvedColor(with: traits).getRed(&r, green: &g, blue: &b, alpha: &a)
        let byte = { (v: CGFloat) in Int((min(max(v, 0), 1) * 255).rounded()) }
        return String(format: "#%02x%02x%02x", byte(r), byte(g), byte(b))
    }
}

/// "Remote images are hidden", with a button to show them, and which
/// trackers were blocked.
private struct PrivacyBanner: View {
    let page: MessagePage
    let loadImages: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if !page.trackers.isEmpty {
                Label("Blocked \(page.trackers.count == 1 ? "a tracker" : "trackers") from \(hosts)", systemImage: "shield.lefthalf.filled")
            }
            if page.remoteHidden {
                HStack {
                    Text("Remote images are hidden to protect your privacy.")
                    Spacer(minLength: 4)
                    Button("Load images", action: loadImages)
                        .buttonStyle(.bordered)
                        .controlSize(.small)
                }
            }
        }
        .font(.footnote)
        .foregroundStyle(.secondary)
        .padding(10)
        .background(.background.tertiary, in: RoundedRectangle(cornerRadius: 8))
    }

    private var hosts: String {
        switch page.trackers.count {
        case 1: page.trackers[0]
        case 2: "\(page.trackers[0]) and \(page.trackers[1])"
        default: "\(page.trackers[0]), \(page.trackers[1]) and \(page.trackers.count - 2) more"
        }
    }
}

/// The web view itself: sized to its content, never scrolling on its own
/// (the conversation scrolls), wide emails scaled down to fit.
struct HTMLView: UIViewRepresentable {
    let model: MailModel
    let html: String
    /// The core's recolouring script, in dark mode.
    let recolor: String?
    let messageId: Int64
    @Binding var height: CGFloat

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> WKWebView {
        let config = WKWebViewConfiguration()
        // The email's own scripts never run (its policy blocks them too).
        config.defaultWebpagePreferences.allowsContentJavaScript = false
        config.setURLSchemeHandler(context.coordinator.pictures, forURLScheme: "cid")
        config.dataDetectorTypes = [.link, .phoneNumber, .address, .calendarEvent]
        // The app's own script, in its own world (the email's stay off):
        // measure the email, and report when a quote is folded or unfolded.
        config.userContentController.addUserScript(WKUserScript(source: Self.foldScript, injectionTime: .atDocumentEnd, forMainFrameOnly: true, in: .defaultClient))
        config.userContentController.add(FoldHeight(context.coordinator), contentWorld: .defaultClient, name: "fold")
        if let recolor {
            config.userContentController.addUserScript(WKUserScript(source: recolor, injectionTime: .atDocumentEnd, forMainFrameOnly: true, in: .defaultClient))
        }
        let web = WKWebView(frame: .zero, configuration: config)
        web.navigationDelegate = context.coordinator
        web.scrollView.isScrollEnabled = false
        web.scrollView.bounces = false
        web.isOpaque = false
        // Behind the page while it loads: the card's colour in dark mode,
        // so the email doesn't flash white.
        web.backgroundColor = recolor == nil ? .white : .secondarySystemBackground
        context.coordinator.watch(web)
        web.loadHTMLString(html, baseURL: nil)
        context.coordinator.loaded = html
        return web
    }

    /// `npEnd()` is where the email ends: the top of an empty marker after
    /// everything in it, plus the body's own padding below. The page's
    /// size can't be trusted for this: an email page has no doctype, and
    /// in that (quirks) mode it's never shorter than the view, and it lags
    /// when the view shrinks. Folding or unfolding a quote reports the new
    /// end (`toggle` doesn't bubble, so it's caught on its way down).
    private static let foldScript = """
    var npMark = document.createElement('div');
    npMark.style.cssText = 'clear:both;height:0;margin:0;padding:0;border:0';
    document.body.appendChild(npMark);
    function npEnd() {
      var below = parseFloat(getComputedStyle(document.body).paddingBottom) || 0;
      return Math.ceil(npMark.getBoundingClientRect().top + window.scrollY + below);
    }
    document.addEventListener('toggle', function () { webkit.messageHandlers.fold.postMessage(npEnd()); }, true);
    """

    func updateUIView(_ web: WKWebView, context: Context) {
        context.coordinator.parent = self
        // "Load images" gives a new page.
        if context.coordinator.loaded != html {
            context.coordinator.loaded = html
            web.loadHTMLString(html, baseURL: nil)
        }
    }

    @MainActor
    final class Coordinator: NSObject, WKNavigationDelegate {
        var parent: HTMLView
        var loaded = ""
        let pictures: InlinePictures
        private var sizeWatch: NSKeyValueObservation?

        init(_ parent: HTMLView) {
            self.parent = parent
            pictures = InlinePictures(model: parent.model, messageId: parent.messageId)
        }

        /// Follow the email's height as it lays out and pictures arrive. A
        /// change in the page's size is the cue to measure (`npEnd`); the
        /// size itself is used only until the app's script has loaded.
        func watch(_ web: WKWebView) {
            sizeWatch = web.scrollView.observe(\.contentSize, options: [.new]) { [weak self, weak web] _, change in
                guard let h = change.newValue?.height, h > 0 else { return }
                Task { @MainActor in
                    guard let self, let web else { return }
                    web.evaluateJavaScript("npEnd()", in: nil, in: .defaultClient) { result in
                        if case .success(let end as NSNumber) = result {
                            self.setHeight(CGFloat(end.doubleValue))
                        } else if h > self.parent.height {
                            self.setHeight(h)
                        }
                    }
                }
            }
        }

        /// A quote was folded or unfolded: take the email's new height. The
        /// size watch alone would miss a fold closing, since the page's
        /// size doesn't shrink with it.
        func foldChanged(height: CGFloat) {
            setHeight(height)
        }

        private func setHeight(_ height: CGFloat) {
            if height > 0, abs(parent.height - height) > 1 { parent.height = height }
        }

        func webView(_ web: WKWebView, didFinish navigation: WKNavigation!) {
            // Newsletters are often 600px wide: scale them to the card, as
            // Mail does, rather than cut them off.
            let width = web.bounds.width
            web.evaluateJavaScript("document.documentElement.scrollWidth") { result, _ in
                guard let content = result as? CGFloat, width > 0, content > width + 1 else { return }
                web.evaluateJavaScript("document.body.style.zoom = '\(width / content)'")
            }
        }

        func webView(_ web: WKWebView, decidePolicyFor action: WKNavigationAction, decisionHandler: @escaping @MainActor (WKNavigationActionPolicy) -> Void) {
            guard let url = action.request.url else { return decisionHandler(.cancel) }
            // The page itself, and the email's own frames.
            if url.absoluteString == "about:blank" || url.scheme == "about" || (action.navigationType == .other && url.scheme == "data") {
                return decisionHandler(.allow)
            }
            decisionHandler(.cancel)
            // Only what the reader tapped leaves the page.
            guard action.navigationType == .linkActivated else { return }
            switch url.scheme?.lowercased() {
            case "mailto":
                parent.model.composeMailto(url)
            case "http", "https", "tel", "sms", "facetime", "maps":
                UIApplication.shared.open(url)
            default:
                break
            }
        }
    }
}

/// Passes the page's fold messages on, holding the coordinator weakly:
/// the web view's content controller keeps its handlers for good, and a
/// strong hold would keep the coordinator and its view alive with it.
private final class FoldHeight: NSObject, WKScriptMessageHandler {
    weak var coordinator: HTMLView.Coordinator?

    init(_ coordinator: HTMLView.Coordinator) {
        self.coordinator = coordinator
    }

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        guard let height = (message.body as? NSNumber)?.doubleValue else { return }
        MainActor.assumeIsolated { coordinator?.foldChanged(height: CGFloat(height)) }
    }
}

/// Pictures sent inside an email (`cid:` links), fetched through the core.
@MainActor
final class InlinePictures: NSObject, WKURLSchemeHandler {
    private let model: MailModel
    private let messageId: Int64
    /// Requests the web view has given up on: answering one would crash.
    private var stopped: Set<ObjectIdentifier> = []

    init(model: MailModel, messageId: Int64) {
        self.model = model
        self.messageId = messageId
    }

    func webView(_ web: WKWebView, start task: any WKURLSchemeTask) {
        guard let url = task.request.url else { return task.didFailWithError(URLError(.badURL)) }
        let cid = (url.absoluteString.dropFirst("cid:".count)).removingPercentEncoding ?? ""
        let key = ObjectIdentifier(task)
        Task {
            let picture = await model.inlineImage(messageId, cid: cid)
            guard !stopped.contains(key) else { return }
            if let picture {
                task.didReceive(URLResponse(url: url, mimeType: picture.mimeType, expectedContentLength: picture.data.count, textEncodingName: nil))
                task.didReceive(picture.data)
                task.didFinish()
            } else {
                task.didFailWithError(URLError(.resourceUnavailable))
            }
        }
    }

    func webView(_ web: WKWebView, stop task: any WKURLSchemeTask) {
        stopped.insert(ObjectIdentifier(task))
    }
}
