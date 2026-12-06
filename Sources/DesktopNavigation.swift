import AppKit
import ApplicationServices

// Search only the supplied sidebar or picker subtree.
func matchingControls(in root: AXUIElement, matching match: (AXUIElement) -> Bool) -> [AXUIElement] {
    var queue = [root], index = 0, result: [AXUIElement] = []
    while index < queue.count && index < 1400 {
        let element = queue[index]
        index += 1
        if match(element) { result.append(element) }
        queue += attribute(element, "AXChildren") as? [AXUIElement] ?? []
    }
    return result
}

func pickerLabel(_ value: String, represents title: String) -> Bool {
    guard !title.isEmpty, value.hasPrefix(title) else { return false }
    let suffix = String(value.dropFirst(title.count))
    return suffix.isEmpty || suffix.range(of: #"^ (?:[0-9]+(?:s|m|h|d|w|mo|y)|now|just now)$"#,
                                           options: .regularExpression) != nil
}

func conversationPicker(_ app: NSRunningApplication) -> AXUIElement? {
    let ax = accessibilityApp(app)
    guard let focus = attribute(ax, "AXFocusedUIElement") else { return nil }
    var element = focus as! AXUIElement
    for _ in 0..<12 {
        if attribute(element, "AXSubrole") as? String == "AXApplicationDialog" {
            let fields = matchingControls(in: element) {
                attribute($0, "AXRole") as? String == "AXComboBox" &&
                (attribute($0, "AXPlaceholderValue") as? String)?.lowercased().contains("conversation") == true
            }
            return fields.isEmpty ? nil : element
        }
        guard let parent = attribute(element, "AXParent") else { return nil }
        element = parent as! AXUIElement
    }
    return nil
}


extension Controller {
    func openChat(_ target: RowTarget) {
        guard revision == target.revision, let provider = activeProvider,
              let app = NSWorkspace.shared.frontmostApplication,
              app.bundleIdentifier == (provider == "codex" ? codex : (provider == "claude" ? claude : agy)),
              let route = surfaceReader.surface(app)?.route, active == provider + "/" + route,
              panel.isVisible else { return }
        navigationTicket += 1
        let ticket = navigationTicket
        if target.chat.id == "__idle__" { return }
        if target.part != .title {
            let same = lockedDetail?.chat.id == target.chat.id && lockedDetail?.part == target.part
            lockedDetail = same ? nil : target
            updateHover()
            return
        }
        lockedDetail = nil
        guard target.chat.id != scope else { updateHover(); return }
        let chat = target.chat
        if provider == "claude" || provider == "codex" {
            let route = provider == "codex" ? chat.id : chat.route
            let prefix = provider == "codex" ? "codex://threads/" : "claude://claude.ai/epitaxy/local_"
            guard let route, UUID(uuidString: route) != nil, let appURL = app.bundleURL,
                  let url = URL(string: prefix + route) else { return }
            NSWorkspace.shared.open([url], withApplicationAt: appURL, configuration: NSWorkspace.OpenConfiguration()) { _,error in
                if error != nil { DispatchQueue.main.async { self.navigationMessage("Couldn’t open this chat", target) } }
            }
            return
        }
        if let sidebar = surfaceReader.sidebar {
            let links = matchingControls(in: sidebar) {
                guard attribute($0,"AXRole") as? String == "AXLink", let url = attribute($0,"AXURL") as? URL else { return false }
                return url.scheme == "https" && url.host == "127.0.0.1" && url.path == "/c/" + chat.id
            }
            if let link = links.first, AXUIElementPerformAction(link, "AXPress" as CFString) == .success { return }
        }
        DispatchQueue.global(qos: .userInitiated).async {
            let pickerTitle: String? = readSnapshot(["--picker-title", chat.id])
            DispatchQueue.main.async {
                guard self.navigationTicket == ticket, self.revision == target.revision,
                      NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier,
                      self.surfaceReader.surface(app)?.route == route else { return }
                self.openPicker(app, target, titleVerified: pickerTitle == chat.title, ticket: ticket, sourceRoute: route)
            }
        }
    }

    func openPicker(_ app: NSRunningApplication, _ target: RowTarget, titleVerified: Bool, ticket: Int, sourceRoute: String) {
        if conversationPicker(app) == nil && Date().timeIntervalSince(lastPickerShortcut) >= 1 {
            lastPickerShortcut = Date()
            for down in [true,false] {
                let event = CGEvent(keyboardEventSource: nil, virtualKey: 40, keyDown: down)
                event?.flags = .maskCommand
                event?.postToPid(app.processIdentifier)
            }
        }
        finishPicker(app, target, titleVerified: titleVerified, ticket: ticket, sourceRoute: sourceRoute, attempts: 6)
    }

    func finishPicker(_ app: NSRunningApplication, _ target: RowTarget, titleVerified: Bool, ticket: Int, sourceRoute: String, attempts: Int) {
        guard revision == target.revision, ticket == navigationTicket,
              NSWorkspace.shared.frontmostApplication?.processIdentifier == app.processIdentifier,
              surfaceReader.surface(app)?.route == sourceRoute else { return }
        if let dialog = conversationPicker(app) {
            if titleVerified {
                let matches = matchingControls(in: dialog) { element in
                    guard attribute(element,"AXRole") as? String == "AXStaticText",
                          let value = attribute(element,"AXValue") as? String else { return false }
                    return pickerLabel(value, represents: target.chat.title)
                }
                if matches.count == 1, AXUIElementPerformAction(matches[0], "AXPress" as CFString) == .success { return }
            }
            if attempts == 3 {
                let search = matchingControls(in: dialog) {
                    attribute($0,"AXRole") as? String == "AXComboBox" &&
                    (attribute($0,"AXPlaceholderValue") as? String)?.lowercased().contains("conversation") == true
                }
                if search.count == 1, (attribute(search[0], "AXValue") as? String ?? "").isEmpty {
                    _ = AXUIElementSetAttributeValue(search[0], "AXValue" as CFString, target.chat.title as CFString)
                }
            }
            if attempts == 0 { navigationMessage("Choose the chat in Antigravity’s picker", target); return }
        }
        if attempts > 0 {
            DispatchQueue.main.asyncAfter(deadline: .now()+0.13) { self.finishPicker(app, target, titleVerified: titleVerified, ticket: ticket, sourceRoute: sourceRoute, attempts: attempts-1) }
        } else { navigationMessage("Conversation picker unavailable", target) }
    }

    func openSubagent(id: String) {
        guard activeProvider == "codex",
              panel.isVisible,
              UUID(uuidString: id) != nil,
              let app = (NSWorkspace.shared.frontmostApplication?.bundleIdentifier == codex
                         ? NSWorkspace.shared.frontmostApplication
                         : NSRunningApplication.runningApplications(withBundleIdentifier: codex).first),
              let appURL = app.bundleURL,
              let url = URL(string: "codex://threads/" + id) else { return }
        lockedDetail = nil
        hoveredDetail = nil
        detailGraceUntil = .distantPast
        NSWorkspace.shared.open([url], withApplicationAt: appURL, configuration: NSWorkspace.OpenConfiguration()) { _, error in
            if error != nil {
                DispatchQueue.main.async {
                    self.notice = ("Couldn’t open subagent", Date().addingTimeInterval(2))
                    self.updateHover()
                }
            }
        }
    }

    func navigationMessage(_ message: String, _ target: RowTarget) {
        guard revision == target.revision else { return }
        notice = (message, Date().addingTimeInterval(2))
        updateHover()
    }
}
