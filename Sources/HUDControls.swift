import AppKit

extension Controller {
    var zoom: CGFloat { CGFloat(pow(1.12, Double(zoomSteps))) }
    @objc func zoomIn() { changeZoom(1) }
    @objc func zoomOut() { changeZoom(-1) }
    func changeZoom(_ step: Int) {
        zoomSteps = min(4, max(-2, zoomSteps + step))
        UserDefaults.standard.set(zoomSteps, forKey: "listZoomSteps")
        tick()
    }
    @objc func toggleOrder() {
        switch order {
        case .recent: order = .cost
        case .cost: order = .activity
        case .activity: order = .recent
        }
        updateHover()
    }
    @objc func toggleHistory() { showAll.toggle(); updateHover() }
    @objc func togglePin() { pinned.toggle(); suppressHover = false; updateHover() }
    @objc func toggleScope() { todayPrices.toggle(); updateHover() }
    @objc func toggleFit() { fitTitles.toggle(); tick() }
    @objc func actualSize() { changeZoom(-zoomSteps) }
    @objc func resetPosition() {
        guard let app = NSWorkspace.shared.frontmostApplication?.bundleIdentifier, [claude,agy,codex].contains(app) else { return }
        UserDefaults.standard.removeObject(forKey: "dragOffset." + app)
        tick()
    }
    @objc func closeList() { pinned = false; lockedDetail = nil; suppressHover = true; updateHover() }
    @objc func options(_ sender: NSButton) {
        let menu = NSMenu()
        let item = menu.addItem(withTitle: showAll ? "Show today’s chats" : "Show 12 recent chats", action: #selector(toggleHistory), keyEquivalent: "")
        item.target = self
        let order = menu.addItem(withTitle: order == .recent ? "Sort by session cost" : (order == .cost ? "Sort by recent spend" : "Sort by most recent"), action: #selector(toggleOrder), keyEquivalent: "")
        order.target = self
        for (label, selector) in [(pinned ? "Unlock list" : "Lock list open", #selector(togglePin)),
                                  (todayPrices ? "Use lifetime estimates" : "Use today’s estimates", #selector(toggleScope)),
                                  (fitTitles ? "Use saved width" : "Auto-fit titles", #selector(toggleFit)),
                                  ("Actual size", #selector(actualSize)), ("Reset position", #selector(resetPosition))] {
            menu.addItem(withTitle: label, action: selector, keyEquivalent: "").target = self
        }
        menu.popUp(positioning: nil, at: NSPoint(x: 0, y: -2), in: sender)
    }

    func configureHeader() {
        headerText.font = .monospacedDigitSystemFont(ofSize: 13, weight: .bold)
        headerText.textColor = NSColor(srgbRed: 0.77, green: 0.86, blue: 0.98, alpha: 1)
        headerText.lineBreakMode = .byTruncatingTail
        headerText.toolTip = "Today's estimates / lifetime estimates for the listed chats. Totals include priced sessions."
        header.addSubview(headerText)
        scopeButton.isBordered = false
        scopeButton.isTransparent = true
        scopeButton.target = self
        scopeButton.action = #selector(toggleScope)
        scopeButton.toolTip = "Switch row estimates between today and lifetime"
        scopeButton.setAccessibilityLabel("Switch cost period")
        header.addSubview(scopeButton)
        controls.wantsLayer = true
        controls.layer?.cornerRadius = 6
        controls.layer?.backgroundColor = NSColor.black.withAlphaComponent(0.65).cgColor
        header.addSubview(controls)
        let specs: [(String, Selector, String)] = [
            ("⇅ Recent", #selector(toggleOrder), "Change session order"),
            ("−", #selector(zoomOut), "Zoom out"), ("+", #selector(zoomIn), "Zoom in"),
            ("≡", #selector(options(_:)), "List options"), ("×", #selector(closeList), "Collapse list")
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
        let h = 20*z
        let buttonWidths = [74, 18, 18, 20, 18].map { CGFloat($0)*z }
        let w = buttonWidths.reduce(0,+)
        controls.frame = NSRect(x: width-w, y: 0, width: w, height: h)
        var x: CGFloat = 0
        for (index, view) in controls.subviews.enumerated() {
            guard let button = view as? NSButton else { continue }
            let text = index == 0 ? ("⇅ " + order.rawValue) : button.title
            button.attributedTitle = NSAttributedString(string: text, attributes: [
                .font: NSFont.systemFont(ofSize: (index == 0 ? 11.5 : 14)*z, weight: .bold),
                .foregroundColor: NSColor.white.withAlphaComponent(0.86)])
            button.frame = NSRect(x: x, y: 0, width: buttonWidths[index], height: h)
            x += buttonWidths[index]
        }
        headerText.frame = NSRect(x: 0, y: 0, width: max(0,width-w-3*z), height: h)
        scopeButton.frame = headerText.frame
    }
}
