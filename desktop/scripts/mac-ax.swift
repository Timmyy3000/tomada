// Presses what a person would press, by its name: mac-ax <app's process> press|dump [name]
import AppKit
import ApplicationServices
let args = CommandLine.arguments
guard let app = NSWorkspace.shared.runningApplications.first(where: { $0.localizedName == args[1] || $0.executableURL?.lastPathComponent == args[1] }) else { print("no process \(args[1])"); exit(1) }
let root = AXUIElementCreateApplication(app.processIdentifier)
// Webviews tell their contents only to someone who asks for them.
AXUIElementSetAttributeValue(root, "AXEnhancedUserInterface" as CFString, kCFBooleanTrue)
AXUIElementSetAttributeValue(root, "AXManualAccessibility" as CFString, kCFBooleanTrue)
func text(_ e: AXUIElement, _ a: String) -> String { var v: CFTypeRef?; AXUIElementCopyAttributeValue(e, a as CFString, &v); return v as? String ?? "" }
func children(_ e: AXUIElement) -> [AXUIElement] { var v: CFTypeRef?; AXUIElementCopyAttributeValue(e, "AXChildren" as CFString, &v); return v as? [AXUIElement] ?? [] }
func walk(_ e: AXUIElement, _ depth: Int, _ seen: (AXUIElement, String, [String]) -> Bool) -> Bool {
    if depth > 60 { return false }
    if seen(e, text(e, "AXRole"), [text(e, "AXTitle"), text(e, "AXDescription"), text(e, "AXValue")]) { return true }
    return children(e).contains { walk($0, depth + 1, seen) }
}
guard AXIsProcessTrusted() else { print("not allowed to use accessibility"); exit(3) }
for _ in 0..<20 {
    var found = false
    if args[2] == "dump" {
        _ = walk(root, 0) { _, role, names in
            let said = names.filter { !$0.isEmpty }.joined(separator: " | ")
            if role != "AXMenuItem" && !said.isEmpty { print("\(role): \(said.prefix(120))"); found = true }
            return false
        }
    } else {
        found = walk(root, 0) { e, role, names in
            guard ["AXButton", "AXMenuItem", "AXRadioButton", "AXLink", "AXCheckBox", "AXSwitch"].contains(role), names.contains(args[3]) else { return false }
            return AXUIElementPerformAction(e, "AXPress" as CFString) == .success
        }
        if found { print("pressed \(args[3])") }
    }
    if found { exit(0) }
    Thread.sleep(forTimeInterval: 0.5)
}
print("found no \(args.count > 3 ? args[3] : "contents")"); exit(2)
