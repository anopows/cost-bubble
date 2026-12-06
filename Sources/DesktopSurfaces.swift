import AppKit
import ApplicationServices

let codex = "com.openai.codex"
let agy = "com.google.antigravity"
let claude = "com.anthropic.claudefordesktop"

func attribute(_ element: AXUIElement, _ key: String) -> CFTypeRef? {
    var result: CFTypeRef?
    return AXUIElementCopyAttributeValue(element, key as CFString, &result) == .success ? result : nil
}

func bounds(_ element: AXUIElement) -> CGRect? {
    guard let position = attribute(element, "AXPosition"), let size = attribute(element, "AXSize"),
          CFGetTypeID(position) == AXValueGetTypeID(), CFGetTypeID(size) == AXValueGetTypeID() else { return nil }
    var point = CGPoint.zero, dimensions = CGSize.zero
    guard AXValueGetValue(position as! AXValue, .cgPoint, &point),
          AXValueGetValue(size as! AXValue, .cgSize, &dimensions) else { return nil }
    return CGRect(origin: point, size: dimensions)
}

func accessibilityApp(_ app: NSRunningApplication) -> AXUIElement {
    let ax = AXUIElementCreateApplication(app.processIdentifier)
    AXUIElementSetMessagingTimeout(ax, 0.25)
    return ax
}

// Traverse structural containers only. Never read chat messages or form values.
func firstMatch(_ root: AXUIElement, _ match: (AXUIElement, String) -> Bool,
                enterWeb: Bool) -> AXUIElement? {
    var queue = [root], index = 0
    while index < queue.count && index < 350 {
        let e = queue[index]
        index += 1
        let role = attribute(e, "AXRole") as? String ?? ""
        if match(e, role) { return e }
        if ["AXWindow", "AXGroup", "AXScrollArea", "AXSplitGroup", "AXTabGroup", "AXUnknown"].contains(role)
            || (role == "AXWebArea" && enterWeb) {
            queue += attribute(e, "AXChildren") as? [AXUIElement] ?? []
        }
    }
    return nil
}

struct Surface {
    let frame: CGRect
    let sidebarEdge: CGFloat
    let route: String?
}

// Reuse the web area, but read its URL every time so navigation is visible immediately.
final class SurfaceReader {
    private var lastWindow: AXUIElement?
    private var lastWeb: AXUIElement?
    private var lastSidebar: AXUIElement?
    private var lastScan = Date.distantPast
    var sidebar: AXUIElement? { lastSidebar }
    private var lastFrame = CGRect.zero

    func surface(_ app: NSRunningApplication) -> Surface? {
        guard let id = app.bundleIdentifier else { return nil }
        let ax = accessibilityApp(app)
        AXUIElementSetAttributeValue(ax, "AXManualAccessibility" as CFString, kCFBooleanTrue)
        guard let win = attribute(ax, "AXFocusedWindow"), CFGetTypeID(win) == AXUIElementGetTypeID() else { return nil }
        let window = win as! AXUIElement
        guard let frame = bounds(window), frame.width > 300 else { return nil }
        let windowChanged = lastWindow.map { !CFEqual($0, window) } ?? true
        if windowChanged || lastFrame != frame
            || Date().timeIntervalSince(lastScan) >= 1 {
            lastScan = Date()
            lastFrame = frame
            lastWindow = window
            lastWeb = firstMatch(window, { e, role in
                guard role == "AXWebArea", let url = attribute(e, "AXURL") as? URL else { return false }
                switch id {
                case codex: return url.scheme == "app"
                case agy: return url.scheme == "https" && url.host == "127.0.0.1"
                    && (attribute(e, "AXTitle") as? String ?? "").contains("Antigravity")
                case claude: return url.scheme == "https" && url.host == "claude.ai"
                default: return false
                }
            }, enterWeb: false)
            lastSidebar = lastWeb.flatMap { web in
                firstMatch(web, { e, role in
                    guard role == "AXGroup", let rect = bounds(e), rect.width >= 100,
                          rect.width < frame.width * 0.7, rect.height > frame.height * 0.65,
                          abs(rect.minX - frame.minX) < 15 else { return false }
                    return id == codex || attribute(e, "AXDescription") as? String == "Sidebar"
                        || attribute(e, "AXTitle") as? String == "Sidebar"
                }, enterWeb: true)
            }
        }
        guard let web = lastWeb else { return nil }
        let sidebar = lastSidebar
        let edge = sidebar.flatMap(bounds)?.maxX ?? frame.minX
        guard let url = attribute(web, "AXURL") as? URL else {
            lastScan = .distantPast
            return nil
        }
        let path = url.pathComponents
        var route: String?
        if id == agy && url.host == "127.0.0.1" && url.scheme == "https" {
            if path.count == 3 && path[1] == "c", let uuid = UUID(uuidString: path[2]) {
                route = uuid.uuidString.lowercased()
            } else if path.count <= 1 || path == ["/", ""] || (path.count == 2 && ["new", "c"].contains(path[1])) {
                route = "new"
            }
        } else if id == claude && url.host == "claude.ai" && url.scheme == "https" && path.count >= 2 && ["epitaxy", "code"].contains(path[1]) {
            if path.count == 3 && path[2].hasPrefix("local_"), let uuid = UUID(uuidString: String(path[2].dropFirst(6))) {
                route = uuid.uuidString.lowercased()
            } else if path.count == 2 || (path.count == 3 && ["", "new"].contains(path[2])) {
                route = "new"
            }
        }
        if id == codex {
            if path.count >= 3, path[1] == "local", let uuid = UUID(uuidString: path[2]) {
                route = uuid.uuidString.lowercased()
            } else {
                route = "current"
            }
        }
        return Surface(frame: frame, sidebarEdge: edge, route: route)
    }
}
