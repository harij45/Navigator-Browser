import Cocoa
import WebKit

final class SmokeTab: NSObject, WKWebExtensionTab {
    weak var ownerWin: SmokeWindow?
    var backingWebView: WKWebView?
    func webView(for context: WKWebExtensionContext) -> WKWebView? { backingWebView }
    func url(for context: WKWebExtensionContext) -> URL? { backingWebView?.url ?? URL(string: "https://example.com/") }
    func title(for context: WKWebExtensionContext) -> String? { "Example" }
    func isSelected(for context: WKWebExtensionContext) -> Bool { true }
    func window(for context: WKWebExtensionContext) -> (any WKWebExtensionWindow)? { ownerWin }
}

final class SmokeWindow: NSObject, WKWebExtensionWindow {
    let tab = SmokeTab()
    override init() {
        super.init()
        tab.ownerWin = self
    }
    func tabs(for context: WKWebExtensionContext) -> [any WKWebExtensionTab] { [tab] }
    func activeTab(for context: WKWebExtensionContext) -> (any WKWebExtensionTab)? { tab }
    func windowType(for context: WKWebExtensionContext) -> WKWebExtension.WindowType { .normal }
    func windowState(for context: WKWebExtensionContext) -> WKWebExtension.WindowState { .normal }
    func isPrivate(for context: WKWebExtensionContext) -> Bool { false }
    func frame(for context: WKWebExtensionContext) -> CGRect { CGRect(x: 0, y: 0, width: 1200, height: 800) }
    func screenFrame(for context: WKWebExtensionContext) -> CGRect { CGRect(x: 0, y: 0, width: 1440, height: 900) }
}

final class SmokeMessageHandler: NSObject, WKScriptMessageHandler {
    var errors: [String] = []
    var signals: [String] = []

    func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
        let text = String(describing: message.body)
        if message.name == "__wbSmokeResult" {
            signals.append(text)
        } else {
            errors.append(text)
        }
    }
}

final class SmokeControllerDelegate: NSObject, WKWebExtensionControllerDelegate {
    let win = SmokeWindow()
    var nsWin: NSWindow?
    var popovers: [NSPopover] = []
    var presented = false

    func webExtensionController(_ controller: WKWebExtensionController, openWindowsFor context: WKWebExtensionContext) -> [any WKWebExtensionWindow] { [win] }
    func webExtensionController(_ controller: WKWebExtensionController, focusedWindowFor context: WKWebExtensionContext) -> (any WKWebExtensionWindow)? { win }
    func webExtensionController(_ controller: WKWebExtensionController, presentActionPopup action: WKWebExtension.Action, for context: WKWebExtensionContext, completionHandler: @escaping ((any Error)?) -> Void) {
        presented = true
        if let pop = action.popupPopover, let cv = nsWin?.contentView {
            popovers.append(pop)
            pop.show(relativeTo: NSRect(x: 300, y: 300, width: 28, height: 28), of: cv, preferredEdge: .minY)
        }
        completionHandler(nil)
    }
}

func extractCompatJS(from repoRoot: URL) -> String {
    let compatPath = repoRoot.appendingPathComponent("src-tauri/src/webext/compat.rs")
    guard let src = try? String(contentsOf: compatPath, encoding: .utf8),
          let startRange = src.range(of: "const CHROME_EXT_COMPAT_JS: &str = r#\"") else {
        return ""
    }
    let afterStart = src[startRange.upperBound...]
    guard let endRange = afterStart.range(of: "\"#;") else {
        return ""
    }
    return String(afterStart[..<endRange.lowerBound])
}

func createSyntheticExtension(compatJS: String) throws -> URL {
    let dir = FileManager.default.temporaryDirectory
        .appendingPathComponent("wb-smoke-ext-\(UUID().uuidString)", isDirectory: true)
    try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)

    let manifest = """
    {
      "manifest_version": 3,
      "name": "Navigator Smoke Extension",
      "version": "1.0.0",
      "permissions": ["storage", "webNavigation"],
      "action": {
        "default_title": "Smoke Test",
        "default_popup": "popup.html"
      },
      "background": {
        "service_worker": "__wb_sw_entry.js"
      }
    }
    """
    try manifest.write(to: dir.appendingPathComponent("manifest.json"), atomically: true, encoding: .utf8)
    try compatJS.write(to: dir.appendingPathComponent("__wb_chrome_compat.js"), atomically: true, encoding: .utf8)

    let swEntry = """
    try { importScripts('__wb_chrome_compat.js'); } catch (e) {}
    importScripts('bg.js');
    """
    try swEntry.write(to: dir.appendingPathComponent("__wb_sw_entry.js"), atomically: true, encoding: .utf8)

    let bgJS = """
    chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
      if (msg && msg.type === 'SMOKE_PING') {
        sendResponse({
          pong: true,
          hasWebNav: Boolean(chrome.webNavigation && chrome.webNavigation.onCommitted),
          hasDeclContent: Boolean(chrome.declarativeContent),
          winNone: chrome.windows ? chrome.windows.WINDOW_ID_NONE : null
        });
      }
      return false;
    });
    """
    try bgJS.write(to: dir.appendingPathComponent("bg.js"), atomically: true, encoding: .utf8)

    let popupHTML = """
    <!DOCTYPE html>
    <html>
    <head>
      <meta charset="utf-8" />
      <style>
        html, body { margin: 0; padding: 0; width: 340px; height: 220px; background: #141720; color: #eef1f6; font-family: -apple-system, sans-serif; }
        #status { padding: 16px; font-size: 13px; }
      </style>
    </head>
    <body>
      <div id="status">Running smoke checks…</div>
      <script src="popup.js"></script>
    </body>
    </html>
    """
    try popupHTML.write(to: dir.appendingPathComponent("popup.html"), atomically: true, encoding: .utf8)

    let popupJS = """
    (async () => {
      const checks = [];
      const ua = navigator.userAgent || '';
      checks.push('uaSafari=' + ua.includes('Safari/'));
      checks.push('hasWebNav=' + Boolean(chrome.webNavigation && chrome.webNavigation.onCommitted));
      checks.push('hasDeclContent=' + Boolean(chrome.declarativeContent));
      checks.push('winIdNone=' + (chrome.windows && chrome.windows.WINDOW_ID_NONE === -1));
      try {
        await chrome.storage.local.set({ smokeKey: 'ok' });
        const got = await chrome.storage.local.get('smokeKey');
        checks.push('storage=' + (got && got.smokeKey === 'ok'));
      } catch (e) {
        checks.push('storage=false:' + e.message);
      }
      try {
        const pong = await new Promise((resolve, reject) => {
          chrome.runtime.sendMessage({ type: 'SMOKE_PING' }, (resp) => {
            if (chrome.runtime.lastError) reject(new Error(chrome.runtime.lastError.message));
            else resolve(resp);
          });
        });
        checks.push('swPing=' + Boolean(pong && pong.pong && pong.hasWebNav));
      } catch (e) {
        checks.push('swPing=false:' + e.message);
      }
      const line = checks.join(' ');
      document.getElementById('status').textContent = line;
      window.webkit.messageHandlers.__wbSmokeResult.postMessage(line);
    })();
    """
    try popupJS.write(to: dir.appendingPathComponent("popup.js"), atomically: true, encoding: .utf8)

    return dir
}

if #unavailable(macOS 15.4) {
    print("[SKIP] WKWebExtension smoke test requires macOS 15.4+")
    exit(0)
}

var targetExtDirs: [(String, URL, Bool)] = [] // (label, url, isSynthetic)
let args = CommandLine.arguments
let scriptURL = URL(fileURLWithPath: args[0]).standardizedFileURL
let repoRoot = scriptURL.deletingLastPathComponent().deletingLastPathComponent()
let compatJS = extractCompatJS(from: repoRoot)
if compatJS.isEmpty {
    print("[FAIL] Could not extract CHROME_EXT_COMPAT_JS from src-tauri/src/webext/compat.rs")
    exit(1)
}

var i = 1
while i < args.count {
    let a = args[i]
    if a == "--ext-dir", i + 1 < args.count {
        let u = URL(fileURLWithPath: args[i + 1], isDirectory: true)
        targetExtDirs.append((u.lastPathComponent, u, false))
        i += 2
    } else if a == "--installed" {
        let appSupport = FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Application Support/com.navigator.desktop/web-extensions", isDirectory: true)
        if let items = try? FileManager.default.contentsOfDirectory(at: appSupport, includingPropertiesForKeys: nil) {
            for item in items.sorted(by: { $0.lastPathComponent < $1.lastPathComponent }) {
                if FileManager.default.fileExists(atPath: item.appendingPathComponent("manifest.json").path) {
                    targetExtDirs.append((item.lastPathComponent, item, false))
                }
            }
        }
        i += 1
    } else {
        i += 1
    }
}

var tempSyntheticDir: URL? = nil
if targetExtDirs.isEmpty {
    do {
        let synth = try createSyntheticExtension(compatJS: compatJS)
        tempSyntheticDir = synth
        targetExtDirs.append(("synthetic-mv3", synth, true))
    } catch {
        print("[FAIL] Could not create synthetic extension: \(error)")
        exit(1)
    }
}

let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let nsWin = NSWindow(
    contentRect: NSRect(x: 100, y: 100, width: 800, height: 600),
    styleMask: [.titled],
    backing: .buffered,
    defer: false
)
nsWin.makeKeyAndOrderFront(nil)

let diagJS = """
(function() {
  function send(kind, args) {
    try {
      const msg = [kind].concat(Array.from(args).map(a => {
        if (a instanceof Error) return a.name + ': ' + a.message;
        try { return typeof a === 'object' ? JSON.stringify(a) : String(a); } catch(_) { return String(a); }
      })).join(' ');
      window.webkit.messageHandlers.__wbSmokeErr.postMessage(msg);
    } catch(_) {}
  }
  const origErr = console.error;
  console.error = function() { send('CONSOLE.ERROR', arguments); return origErr.apply(console, arguments); };
  window.addEventListener('error', e => send('WINDOW.ERROR', [e.message, e.filename, e.lineno]));
  window.addEventListener('unhandledrejection', e => send('UNHANDLED_REJECTION', [e.reason]));
})();
"""

func cleanupTemp() {
    if let d = tempSyntheticDir {
        try? FileManager.default.removeItem(at: d)
    }
}

Task { @MainActor in
    var failed = false

    for (label, extDir, isSynthetic) in targetExtDirs {
        let cfg = WKWebExtensionController.Configuration.nonPersistent()
        let wvCfg = cfg.webViewConfiguration ?? WKWebViewConfiguration()
        wvCfg.applicationNameForUserAgent = "Version/18.4 Safari/605.1.15"
        let msgHandler = SmokeMessageHandler()
        wvCfg.userContentController.add(msgHandler, name: "__wbSmokeErr")
        wvCfg.userContentController.add(msgHandler, name: "__wbSmokeResult")
        if !compatJS.isEmpty {
            wvCfg.userContentController.addUserScript(
                WKUserScript(source: compatJS, injectionTime: .atDocumentStart, forMainFrameOnly: false)
            )
        }
        wvCfg.userContentController.addUserScript(
            WKUserScript(source: diagJS, injectionTime: .atDocumentStart, forMainFrameOnly: false)
        )
        cfg.webViewConfiguration = wvCfg

        let ctrl = WKWebExtensionController(configuration: cfg)
        let del = SmokeControllerDelegate()
        del.nsWin = nsWin
        let tabWvCfg = WKWebViewConfiguration()
        tabWvCfg.webExtensionController = ctrl
        let tabWv = WKWebView(frame: NSRect(x: 0, y: 0, width: 400, height: 300), configuration: tabWvCfg)
        tabWv.loadHTMLString("<!doctype html><html><body><h1>Example</h1></body></html>", baseURL: URL(string: "https://example.com/"))
        del.win.tab.backingWebView = tabWv
        ctrl.delegate = del
        ctrl.didOpenWindow(del.win)
        ctrl.didFocusWindow(del.win)
        ctrl.didOpenTab(del.win.tab)
        ctrl.didActivateTab(del.win.tab, previousActiveTab: nil)

        do {
            let ext = try await WKWebExtension(resourceBaseURL: extDir)
            let ctx = WKWebExtensionContext(for: ext)
            ctx.uniqueIdentifier = label
            ctx.baseURL = URL(string: "webkit-extension://\(label)/")!
            for p in ext.requestedPermissions { ctx.setPermissionStatus(.grantedExplicitly, for: p) }
            for m in ext.allRequestedMatchPatterns { ctx.setPermissionStatus(.grantedExplicitly, for: m) }
            try ctrl.load(ctx)

            await withCheckedContinuation { (cont: CheckedContinuation<Void, Never>) in
                ctx.loadBackgroundContent { _ in
                    cont.resume()
                }
            }

            try? await Task.sleep(nanoseconds: 250_000_000)
            ctx.userGesturePerformed(in: del.win.tab)
            ctx.performAction(for: del.win.tab)
            try? await Task.sleep(nanoseconds: 1_200_000_000)

            let act = ctx.action(for: del.win.tab)
            let popSize = act?.popupPopover?.contentSize ?? .zero
            let shown = act?.popupPopover?.isShown ?? false

            if isSynthetic {
                let signal = msgHandler.signals.last ?? ""
                let okUA = signal.contains("uaSafari=true")
                let okWebNav = signal.contains("hasWebNav=true")
                let okDecl = signal.contains("hasDeclContent=true")
                let okWinNone = signal.contains("winIdNone=true")
                let okStorage = signal.contains("storage=true")
                let okSw = signal.contains("swPing=true")
                let okSize = popSize.width >= 300 && popSize.height >= 180
                let okErrors = msgHandler.errors.isEmpty

                if okUA && okWebNav && okDecl && okWinNone && okStorage && okSw && okSize && okErrors && shown {
                    print("[PASS] \(label): popup \(Int(popSize.width))x\(Int(popSize.height)), \(signal)")
                } else {
                    failed = true
                    print("[FAIL] \(label): shown=\(shown) size=\(Int(popSize.width))x\(Int(popSize.height)) signal='\(signal)' errors=\(msgHandler.errors)")
                }
            } else {
                let name = ext.displayName ?? label
                let okErrors = msgHandler.errors.isEmpty
                if shown && okErrors {
                    print("[PASS] \(name) (\(label)): popup \(Int(popSize.width))x\(Int(popSize.height)), 0 runtime errors")
                } else {
                    failed = true
                    print("[FAIL] \(name) (\(label)): shown=\(shown) size=\(Int(popSize.width))x\(Int(popSize.height)) errors=\(msgHandler.errors)")
                }
            }

            for p in del.popovers { p.close() }
            try? ctrl.unload(ctx)
        } catch {
            failed = true
            print("[FAIL] \(label): \(error)")
        }
    }

    cleanupTemp()
    fflush(stdout)
    exit(failed ? 1 : 0)
}

DispatchQueue.main.asyncAfter(deadline: .now() + 20.0) {
    print("[FAIL] WKWebExtension smoke test timed out")
    cleanupTemp()
    exit(2)
}

app.run()
