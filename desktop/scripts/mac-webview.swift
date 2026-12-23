// Shows a page in the system's own web view, as Tomada does, prints what it says after a while, and saves what is seen.
//   mac-webview <page.html> <picture.png>
import AppKit
import WebKit
let args = CommandLine.arguments
let app = NSApplication.shared; app.setActivationPolicy(.regular)
let window = NSWindow(contentRect: NSRect(x: 100, y: 100, width: 1300, height: 760), styleMask: [.titled], backing: .buffered, defer: false)
let view = WKWebView(frame: window.contentView!.bounds); window.contentView!.addSubview(view)
let page = URL(fileURLWithPath: args[1]); view.loadFileURL(page, allowingReadAccessTo: page.deletingLastPathComponent())
window.makeKeyAndOrderFront(nil); app.activate(ignoringOtherApps: true)
DispatchQueue.main.asyncAfter(deadline: .now() + 5) {
    view.evaluateJavaScript("said()") { said, error in
        print(said ?? "nothing", error.map { "\($0)" } ?? "")
        let shot = Process(); shot.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture"); shot.arguments = ["-x", args[2]]; try? shot.run(); shot.waitUntilExit()
        exit(0)
    }
}
app.run()
