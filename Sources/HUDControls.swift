import AppKit
import Carbon.HIToolbox

extension Controller {
    var zoom: CGFloat { CGFloat(pow(1.12, Double(zoomSteps))) }
    @objc func zoomIn() { changeZoom(1) }
    @objc func zoomOut() { changeZoom(-1) }
    func changeZoom(_ step: Int) {
        zoomSteps = min(4, max(-2, zoomSteps + step))
        UserDefaults.standard.set(zoomSteps, forKey: "listZoomSteps")
        updateStatusMenu()
        tick()
    }
    @objc func toggleOrder() {
        switch order {
        case .decay: order = .cost
        case .cost: order = .recent
        case .recent: order = .decay
        }
        UserDefaults.standard.set(order.rawValue, forKey: "sessionOrder")
        updateHover()
    }
    @objc func toggleHistory() {
        showAll.toggle()
        UserDefaults.standard.set(showAll, forKey: "showAllChats")
        updateHover()
    }
    @objc func togglePin() { pinned.toggle(); suppressHover = false; updateHover() }
    @objc func toggleFit() {
        fitTitles.toggle()
        UserDefaults.standard.set(fitTitles, forKey: "fitTitles")
        tick()
    }
    @objc func actualSize() { changeZoom(-zoomSteps) }
    @objc func resetPosition() {
        UserDefaults.standard.removeObject(forKey: "pillWidth")
        if let app = NSWorkspace.shared.frontmostApplication?.bundleIdentifier, [claude, agy, codex].contains(app) {
            UserDefaults.standard.removeObject(forKey: "dragOffset." + app)
        }
        tick()
    }
    @objc func toggleHUDVisible() {
        hudHidden.toggle()
        UserDefaults.standard.set(hudHidden, forKey: "hudHidden")
        updateStatusMenu()
        if hudHidden {
            detailPanel.orderOut(nil)
            panel.orderOut(nil)
            unregisterZoomHotKeys()
            syncOutsideClickMonitor(active: false)
        } else {
            tick()
        }
    }
    @objc func closeList() {
        pinned = false
        lockedDetail = nil
        hoveredDetail = nil
        detailGraceUntil = .distantPast
        suppressHover = true
        hoverActive = false
        collapseTimer?.invalidate()
        collapseTimer = nil
        updateHover()
    }
    func handleEscape() {
        if lockedDetail != nil {
            lockedDetail = nil
            updateHover()
        } else {
            closeList()
        }
    }

    @objc func options(_ sender: NSButton) {
        let menu = NSMenu()
        let item = menu.addItem(withTitle: showAll ? "Show today’s chats" : "Show 12 recent chats",
                                action: #selector(toggleHistory), keyEquivalent: "")
        item.target = self
        let nextOrderTitle = order == .decay ? "Sort by today’s cost" : (order == .cost ? "Sort by most recent" : "Sort by decay")
        let orderItem = menu.addItem(withTitle: nextOrderTitle, action: #selector(toggleOrder), keyEquivalent: "")
        orderItem.target = self
        for (label, selector) in [(pinned ? "Unlock list" : "Lock list open", #selector(togglePin)),
                                  (fitTitles ? "Use saved width" : "Auto-fit titles", #selector(toggleFit)),
                                  ("Actual size (⌘0)", #selector(actualSize)),
                                  ("Reset position & width", #selector(resetPosition)),
                                  ("Hide Floating HUD", #selector(toggleHUDVisible))] {
            menu.addItem(withTitle: label, action: selector, keyEquivalent: "").target = self
        }
        menu.popUp(positioning: nil, at: NSPoint(x: 0, y: -2), in: sender)
    }

    func configureHeader() {
        headerText.font = .monospacedDigitSystemFont(ofSize: 13, weight: .bold)
        headerText.textColor = NSColor(srgbRed: 0.77, green: 0.86, blue: 0.98, alpha: 1)
        headerText.lineBreakMode = .byTruncatingTail
        headerText.toolTip = "Today’s total spend across all sessions in this app."
        header.addSubview(headerText)
        controls.wantsLayer = true
        controls.layer?.cornerRadius = 6
        controls.layer?.backgroundColor = NSColor.black.withAlphaComponent(0.55).cgColor
        header.addSubview(controls)
        let specs: [(String, Selector, String)] = [
            ("⇅ Decay", #selector(toggleOrder), "Change session order"),
            ("−", #selector(zoomOut), "Zoom out (⌘−)"), ("+", #selector(zoomIn), "Zoom in (⌘+)"),
            ("≡", #selector(options(_:)), "List options"), ("×", #selector(closeList), "Collapse list (Esc)")
        ]
        for (label, action, tip) in specs {
            let button = NSButton(title: label, target: self, action: action)
            button.isBordered = false
            button.setButtonType(.momentaryChange)
            if controls.subviews.isEmpty {
                button.wantsLayer = true
                button.layer?.cornerRadius = 5
                button.layer?.backgroundColor = NSColor.white.withAlphaComponent(0.10).cgColor
            }
            button.toolTip = tip
            controls.addSubview(button)
        }
    }

    func positionHeader(_ width: CGFloat, _ z: CGFloat) {
        let h = 20 * z
        let buttonWidths = [74, 18, 18, 20, 18].map { CGFloat($0) * z }
        let w = buttonWidths.reduce(0, +)
        controls.frame = NSRect(x: width - w, y: 0, width: w, height: h)
        var x: CGFloat = 0
        for (index, view) in controls.subviews.enumerated() {
            guard let button = view as? NSButton else { continue }
            let text = index == 0 ? ("⇅ " + order.rawValue) : button.title
            button.attributedTitle = NSAttributedString(string: text, attributes: [
                .font: NSFont.systemFont(ofSize: (index == 0 ? 11.5 : 14) * z, weight: .bold),
                .foregroundColor: NSColor.white.withAlphaComponent(0.88)])
            button.frame = NSRect(x: x, y: 0, width: buttonWidths[index], height: h)
            x += buttonWidths[index]
        }
        headerText.frame = NSRect(x: 0, y: 0, width: max(0, width - w - 3 * z), height: h)
    }

    func updateStatusMenu() {
        guard let item = statusItem else { return }
        let name = Bundle.main.object(forInfoDictionaryKey: "CFBundleDisplayName") as? String ?? "Cost Bubble"
        if let summary = dailySummary {
            let formatted = summary.total.display
            item.button?.title = " " + formatted
            item.button?.font = .monospacedDigitSystemFont(ofSize: 12, weight: .semibold)
            item.button?.toolTip = "\(name) — Today: \(formatted)"
        } else {
            item.button?.title = ""
            item.button?.toolTip = name
        }
        let menu = NSMenu()
        if let summary = dailySummary {
            let headerItem = NSMenuItem(title: "Today across apps   " + summary.total.display,
                                        action: nil, keyEquivalent: "")
            menu.addItem(headerItem)
            for (label, entry) in [("  Codex", summary.codex),
                                   ("  Claude Code", summary.claude),
                                   ("  Antigravity", summary.antigravity)] {
                let text = entry?.display ?? "unavailable"
                menu.addItem(withTitle: "\(label): \(text)", action: nil, keyEquivalent: "")
            }
            menu.addItem(.separator())
        } else {
            menu.addItem(withTitle: name, action: nil, keyEquivalent: "")
            menu.addItem(.separator())
        }
        let toggleItem = menu.addItem(withTitle: hudHidden ? "Show Floating HUD" : "Hide Floating HUD",
                                      action: #selector(toggleHUDVisible), keyEquivalent: "")
        toggleItem.target = self
        let zoomInItem = menu.addItem(withTitle: "Zoom In", action: #selector(zoomIn), keyEquivalent: "+")
        zoomInItem.target = self
        let zoomOutItem = menu.addItem(withTitle: "Zoom Out", action: #selector(zoomOut), keyEquivalent: "-")
        zoomOutItem.target = self
        let resetZoomItem = menu.addItem(withTitle: "Actual Size (\(Int((zoom * 100).rounded()))%)",
                                         action: #selector(actualSize), keyEquivalent: "0")
        resetZoomItem.target = self
        menu.addItem(.separator())
        menu.addItem(withTitle: "Open Accessibility Settings…", action: #selector(openPermissions), keyEquivalent: "").target = self
        menu.addItem(withTitle: "Quit " + name, action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        item.menu = menu
    }

    func setupZoomShortcuts() {
        var eventSpec = EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed))
        let selfPtr = Unmanaged.passUnretained(self).toOpaque()
        InstallEventHandler(GetApplicationEventTarget(), { _, eventRef, userData in
            guard let eventRef, let userData else { return noErr }
            var hotKeyID = EventHotKeyID()
            let status = GetEventParameter(eventRef, EventParamName(kEventParamDirectObject),
                                           EventParamType(typeEventHotKeyID), nil,
                                           MemoryLayout<EventHotKeyID>.size, nil, &hotKeyID)
            guard status == noErr else { return noErr }
            let controller = Unmanaged<Controller>.fromOpaque(userData).takeUnretainedValue()
            DispatchQueue.main.async {
                switch hotKeyID.id {
                case 1, 4: controller.changeZoom(1)
                case 2, 5: controller.changeZoom(-1)
                case 3, 6: controller.actualSize()
                case 7: controller.handleEscape()
                default: break
                }
            }
            return noErr
        }, 1, &eventSpec, selfPtr, &hotKeyHandler)
    }

    func syncZoomHotKeys(active: Bool) {
        if active == hotKeysActive { return }
        if active {
            let sig: OSType = 0x43425A4D // 'CBZM'
            let specs: [(UInt32, UInt32, UInt32)] = [
                (1, UInt32(kVK_ANSI_Equal), UInt32(cmdKey)),
                (2, UInt32(kVK_ANSI_Minus), UInt32(cmdKey)),
                (3, UInt32(kVK_ANSI_0), UInt32(cmdKey)),
                (4, UInt32(kVK_ANSI_KeypadPlus), UInt32(cmdKey)),
                (5, UInt32(kVK_ANSI_KeypadMinus), UInt32(cmdKey)),
                (6, UInt32(kVK_ANSI_Keypad0), UInt32(cmdKey)),
                (7, UInt32(kVK_Escape), 0),
            ]
            for (id, keyCode, mods) in specs {
                var ref: EventHotKeyRef?
                let hkID = EventHotKeyID(signature: sig, id: id)
                if RegisterEventHotKey(keyCode, mods, hkID, GetApplicationEventTarget(), 0, &ref) == noErr, let ref {
                    hotKeyRefs.append(ref)
                }
            }
            hotKeysActive = true
        } else {
            unregisterZoomHotKeys()
        }
    }

    func unregisterZoomHotKeys() {
        for ref in hotKeyRefs { UnregisterEventHotKey(ref) }
        hotKeyRefs.removeAll()
        hotKeysActive = false
    }
}
