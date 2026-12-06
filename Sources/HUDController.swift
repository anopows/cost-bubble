import AppKit
import ApplicationServices
import Carbon.HIToolbox

final class Controller: NSObject, NSApplicationDelegate {
    let panel = HUDPanel(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel],
                         backing: .buffered, defer: false)
    let dragSurface = DragSurface()
    let header = NSView(), controls = NSView(), headerText = NSTextField(labelWithString: "")
    let detailPanel = HUDPanel(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel],
                               backing: .buffered, defer: false)
    let detailSurface = HoverVisualEffectView()
    let detailScroll = NSScrollView()
    let breakdown = BreakdownView()
    var lines: [ChatLine] = []
    var currentTitle = ""
    var rowChats: [RecentChat] = []
    var tokenDetails: [String: (time: Date, detail: TokenDetail?)] = [:]
    var detailPending = Set<String>()
    var notice: (text: String, until: Date)?
    var navigationTicket = 0
    var lastPickerShortcut = Date.distantPast
    var pinned = false
    var fitTitles = UserDefaults.standard.bool(forKey: "fitTitles")
    var pillFrame = CGRect.zero
    var suppressHover = false
    var showAll = UserDefaults.standard.bool(forKey: "showAllChats")
    var hudHidden = UserDefaults.standard.bool(forKey: "hudHidden")
    var order = SessionOrder(rawValue: UserDefaults.standard.string(forKey: "sessionOrder") ?? "") ?? .decay
    var renderedOrder = SessionOrder.decay
    var lockedDetail: RowTarget?
    var hoveredDetail: RowTarget?
    var detailGraceUntil = Date.distantPast
    var hoverActive = false
    var collapseTimer: Timer?
    var spending: [String: (time: Date, value: SpendDetail?)] = [:]
    var spendInFlight = false
    var activity: [String: [String: SpendDetail]] = [:]
    var renderedZoom: CGFloat = 0
    var zoomSteps = min(4, max(-2, UserDefaults.standard.integer(forKey: "listZoomSteps")))
    var dailyReports: [String: [String: Usage]] = [:]
    var rawDailyTotal: [String: DailyTotal] = [:]
    var rawDailyCount: [String: Int] = [:]
    var dailySummary: DailySummary?
    var dailySummaryPending = false
    var lastDailySummary = Date.distantPast
    var displayedRows: [DisplayRow] = []
    var recentChats: [RecentChat] = []
    var nextList = Date.distantPast
    var pendingList: Int?
    let surfaceReader = SurfaceReader()
    var active: String?, scope: String?
    var idleSurface = false
    var revision = 0, pendingIdentity: Int?
    var nextIdentity = Date.distantPast
    var reports: [String: [String: Usage]] = [:]
    var reportTime: [String: Date] = [:]
    var reportPending = Set<String>()
    var activeProvider: String? { active?.components(separatedBy: "/").first }
    var statusItem: NSStatusItem?
    var hotKeyHandler: EventHandlerRef?
    var hotKeyRefs: [EventHotKeyRef] = []
    var hotKeysActive = false
    var outsideClickMonitor: Any?

    func applicationDidFinishLaunching(_ note: Notification) {
        NSApp.setActivationPolicy(.accessory)
        let name = Bundle.main.object(forInfoDictionaryKey: "CFBundleDisplayName") as? String ?? "Cost Bubble"
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        item.button?.image = NSImage(systemSymbolName: "gauge.medium", accessibilityDescription: name)
        item.button?.imagePosition = .imageLeading
        if item.button?.image == nil { item.button?.title = "Σ" }
        statusItem = item
        updateStatusMenu()
        configurePanels()
        setupZoomShortcuts()
        NSWorkspace.shared.notificationCenter.addObserver(self, selector: #selector(tick),
            name: NSWorkspace.didActivateApplicationNotification, object: nil)
        Timer.scheduledTimer(withTimeInterval: 0.2, repeats: true) { [weak self] _ in self?.tick() }
        let trusted = AXIsProcessTrusted()
        let previouslyTrusted = UserDefaults.standard.bool(forKey: "accessibilityAvailable")
        UserDefaults.standard.set(trusted, forKey: "accessibilityAvailable")
        if !trusted && (previouslyTrusted || !UserDefaults.standard.bool(forKey: "didRequestAccessibility")) {
            UserDefaults.standard.set(true, forKey: "didRequestAccessibility")
            let options = [kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true]
            _ = AXIsProcessTrustedWithOptions(options as CFDictionary)
        }
        refreshDailySummary()
        tick()
    }

    func applicationWillTerminate(_ notification: Notification) {
        unregisterZoomHotKeys()
        syncOutsideClickMonitor(active: false)
    }

    func syncOutsideClickMonitor(active: Bool) {
        if active {
            guard outsideClickMonitor == nil else { return }
            outsideClickMonitor = NSEvent.addGlobalMonitorForEvents(matching: [.leftMouseDown, .rightMouseDown]) { [weak self] _ in
                DispatchQueue.main.async {
                    guard let self, self.lockedDetail != nil else { return }
                    let pt = NSEvent.mouseLocation
                    let insidePanel = self.panel.isVisible && self.panel.frame.contains(pt)
                    let insideDetail = self.detailPanel.isVisible && self.detailPanel.frame.contains(pt)
                    if !insidePanel && !insideDetail {
                        self.dismissLockedDetail()
                    }
                }
            }
        } else if let monitor = outsideClickMonitor {
            NSEvent.removeMonitor(monitor)
            outsideClickMonitor = nil
        }
    }

    func dismissLockedDetail() {
        lockedDetail = nil
        hoveredDetail = nil
        detailGraceUntil = .distantPast
        if !pointerInsideHUD() { hoverActive = false }
        syncOutsideClickMonitor(active: false)
        updateHover()
    }

    func configurePanels() {
        panel.backgroundColor = .clear
        panel.isOpaque = false
        panel.hasShadow = true
        panel.level = .floating
        panel.becomesKeyOnlyIfNeeded = true
        panel.hidesOnDeactivate = false
        panel.collectionBehavior = [.moveToActiveSpace, .fullScreenAuxiliary, .ignoresCycle]
        panel.onZoomStep = { [weak self] in self?.changeZoom($0) }
        panel.onZoomReset = { [weak self] in self?.actualSize() }
        panel.onEscape = { [weak self] in self?.handleEscape() }

        let bg = dragSurface
        bg.wantsLayer = true
        bg.material = .hudWindow
        bg.blendingMode = .behindWindow
        bg.state = .active
        bg.appearance = NSAppearance(named: .darkAqua)
        bg.layer?.borderWidth = 1
        bg.layer?.cornerRadius = 9
        bg.layer?.masksToBounds = true
        bg.setGlassStyle(expanded: false)
        panel.contentView = bg

        detailPanel.isOpaque = false
        detailPanel.backgroundColor = .clear
        detailPanel.hasShadow = true
        detailPanel.level = .floating
        detailPanel.becomesKeyOnlyIfNeeded = true
        detailPanel.hidesOnDeactivate = false
        detailPanel.ignoresMouseEvents = false
        detailPanel.collectionBehavior = panel.collectionBehavior
        detailPanel.onZoomStep = { [weak self] in self?.changeZoom($0) }
        detailPanel.onZoomReset = { [weak self] in self?.actualSize() }
        detailPanel.onEscape = { [weak self] in self?.handleEscape() }

        let detail = detailSurface
        detail.material = .hudWindow
        detail.blendingMode = .behindWindow
        detail.state = .active
        detail.appearance = bg.appearance
        detail.wantsLayer = true
        detail.layer?.cornerRadius = 9
        detail.layer?.masksToBounds = true
        detail.layer?.borderColor = NSColor.white.withAlphaComponent(0.16).cgColor
        detail.layer?.borderWidth = 1
        detail.hoverChanged = { [weak self] in self?.handleHoverEvent() }
        detailPanel.contentView = detail

        breakdown.wantsLayer = true
        breakdown.layer?.backgroundColor = NSColor(srgbRed: 0.06, green: 0.066, blue: 0.088, alpha: 0.86).cgColor
        breakdown.onSelectSubagent = { [weak self] subID in self?.openSubagent(id: subID) }
        breakdown.onDismiss = { [weak self] in self?.dismissLockedDetail() }

        detailScroll.drawsBackground = false
        detailScroll.borderType = .noBorder
        detailScroll.hasVerticalScroller = false
        detailScroll.hasHorizontalScroller = false
        detailScroll.autohidesScrollers = true
        detailScroll.autoresizingMask = [.width, .height]
        detailScroll.documentView = breakdown
        detail.addSubview(detailScroll)

        configureHeader()
        header.isHidden = true
        bg.addSubview(header)
        dragSurface.rowAt = { [weak self] in self?.target(at: $0) }
        dragSurface.openRow = { [weak self] in self?.openChat($0) }
        dragSurface.zoomBy = { [weak self] in self?.changeZoom($0) }
        dragSurface.hoverChanged = { [weak self] in self?.handleHoverEvent() }
    }

    @objc func openPermissions() {
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility") {
            NSWorkspace.shared.open(url)
        }
    }

    func pointerInsideHUD() -> Bool {
        let mouse = NSEvent.mouseLocation
        if panel.isVisible && panel.frame.contains(mouse) { return true }
        if detailPanel.isVisible && detailPanel.frame.insetBy(dx: -4, dy: -6).contains(mouse) { return true }
        return false
    }

    func handleHoverEvent() {
        if pointerInsideHUD() {
            collapseTimer?.invalidate()
            collapseTimer = nil
            hoverActive = true
            updateHover()
        } else {
            scheduleCollapseIfOutside()
        }
    }

    func scheduleCollapseIfOutside() {
        guard collapseTimer == nil else { return }
        collapseTimer = Timer.scheduledTimer(withTimeInterval: 0.24, repeats: false) { [weak self] _ in
            guard let self else { return }
            self.collapseTimer = nil
            if !self.pointerInsideHUD() {
                self.hoverActive = false
                self.hoveredDetail = nil
                self.suppressHover = false
                self.updateHover()
            }
        }
    }

    func updateHover() {
        guard (scope != nil || idleSurface), let provider = activeProvider, !pillFrame.isEmpty, !hudHidden else {
            syncZoomHotKeys(active: false)
            syncOutsideClickMonitor(active: false)
            return
        }
        let inside = pointerInsideHUD()
        if inside {
            collapseTimer?.invalidate()
            collapseTimer = nil
            hoverActive = true
        } else if hoverActive && collapseTimer == nil {
            scheduleCollapseIfOutside()
        }
        if !inside && !hoverActive { suppressHover = false }
        if let lockedDetail, lockedDetail.chat.id != scope && !recentChats.contains(where: { $0.id == lockedDetail.chat.id }) {
            self.lockedDetail = nil
        }
        syncOutsideClickMonitor(active: lockedDetail != nil)
        let expanded = (inside || hoverActive || pinned || lockedDetail != nil) && !suppressHover && !dragSurface.dragging && !dragSurface.resizingLeft && panel.isVisible
        // Only capture global shortcuts while the user is actively interacting with the HUD (not when pinned in background).
        let shortcutsActive = panel.isVisible && (inside || panel.isKeyWindow || detailPanel.isKeyWindow)
        syncZoomHotKeys(active: shortcutsActive)
        if dragSurface.expandedGlass != expanded {
            dragSurface.setGlassStyle(expanded: expanded)
        }
        if expanded { refreshList(provider) }
        let daily = dailyReports[provider]
        let lifetime = reports[provider]
        let now = Date().timeIntervalSince1970
        let candidates = scope != nil ? recentChats.filter { $0.id != scope } : recentChats
        var others = candidates
        func metrics(_ id: String) -> SpendDetail? {
            spending[provider + "/" + id]?.value ?? activity[provider]?[id]
        }
        if expanded && !showAll {
            others = candidates.filter { chat in
                daily?[chat.id] != nil || (metrics(chat.id)?.decayScore(now: now) ?? 0) >= SessionPresentation.burnCutoff ||
                chat.updated.map { Calendar.current.isDateInToday(Date(timeIntervalSince1970: $0)) } == true
            }
        }
        if order == .decay {
            others.sort { a, b in
                let left = metrics(a.id)?.decayScore(now: now) ?? 0
                let right = metrics(b.id)?.decayScore(now: now) ?? 0
                if abs(left - right) > 1e-6 { return left > right }
                let lc = daily?[a.id]?.cost ?? -1, rc = daily?[b.id]?.cost ?? -1
                if lc != rc { return lc > rc }
                return (a.updated ?? 0) > (b.updated ?? 0)
            }
        } else if order == .cost {
            others.sort { a, b in
                let left = daily?[a.id]?.cost ?? -1, right = daily?[b.id]?.cost ?? -1
                return left == right ? (a.updated ?? 0) > (b.updated ?? 0) : left > right
            }
        }
        let z = zoom
        dragSurface.zoom = z
        let rowH = (20 * z).rounded()
        let visible = panel.screen?.visibleFrame ?? NSScreen.main?.visibleFrame ?? pillFrame
        let capacity = max(1, Int((visible.height - 32 * z) / rowH))
        let compact = SessionPresentation.compact(others, now: now, metrics: metrics)

        let chats: [RecentChat]
        var isIdleFallbackRow = false
        if let scope {
            let current = recentChats.first { $0.id == scope }
            let selected = RecentChat(id: scope, title: currentTitle, updated: current?.updated)
            chats = [selected] + (expanded ? Array(others.prefix(min(capacity - 1, 11))) : Array(compact.prefix(capacity - 1)))
        } else if expanded {
            let list = Array(others.prefix(min(capacity, 12)))
            if !list.isEmpty {
                chats = list
            } else if let fallback = recentChats.first {
                chats = [fallback]
            } else {
                chats = [RecentChat(id: "__idle__", title: "New chat", updated: nil)]
                isIdleFallbackRow = true
            }
        } else if !compact.isEmpty {
            chats = Array(compact.prefix(capacity))
        } else {
            // Ensure at least one very transparent entry stays visible on AGY New Chat so today's list is always reachable.
            isIdleFallbackRow = true
            if let topToday = candidates.max(by: { (daily?[$0.id]?.cost ?? -1) < (daily?[$1.id]?.cost ?? -1) }),
               (daily?[topToday.id]?.cost ?? 0) > 0 {
                chats = [topToday]
            } else if let latest = recentChats.first {
                chats = [latest]
            } else {
                chats = [RecentChat(id: "__idle__", title: "New chat", updated: nil)]
            }
        }

        if let lockedDetail, !chats.contains(where: { $0.id == lockedDetail.chat.id }) {
            self.lockedDetail = nil
            updateHover()
            return
        }
        refreshTokenDetails(provider, chats: chats.filter { $0.id != "__idle__" })
        let showArrow = scope != nil && chats.count > 1
        let rows = chats.map { chat -> DisplayRow in
            if chat.id == "__idle__" {
                return DisplayRow(
                    amount: "$0.00",
                    title: chat.title,
                    tooltip: "Hover to view today’s sessions",
                    current: false,
                    showArrow: false,
                    contextFraction: nil,
                    contextTokens: nil,
                    agentCount: 0,
                    opacity: SessionPresentation.rowOpacity(current: false, expanded: expanded, decayScore: 0, fallbackIdle: true),
                    burnHot: false,
                    cacheWarnPercent: nil
                )
            }
            let stats = daily?[chat.id]
            let amount: String
            if let stats {
                amount = stats.displayCost
            } else if daily != nil {
                amount = "$0.00"
            } else {
                amount = formattedCost(nil, pending: true)
            }
            let detail = tokenDetails[provider + "/" + chat.id]?.detail
            let spend = metrics(chat.id)
            let decay = spend?.decayScore(now: now) ?? 0
            let isCurrent = scope != nil && chat.id == scope
            return DisplayRow(
                amount: amount,
                title: chat.title,
                tooltip: usageTip(stats, amount: amount),
                current: isCurrent,
                showArrow: showArrow,
                contextFraction: detail?.fraction,
                contextTokens: detail?.context,
                agentCount: helpers(provider, chat.id).filter { !$0.reviewer }.count,
                opacity: SessionPresentation.rowOpacity(current: isCurrent, expanded: expanded, decayScore: decay, fallbackIdle: isIdleFallbackRow),
                burnHot: spend?.isBurnHot(now: now) ?? false,
                cacheWarnPercent: stats?.cacheWarningPercent(contextTokens: detail?.context)
            )
        }
        let h = expanded ? (32 * z).rounded() + rowH * CGFloat(rows.count) : pillFrame.height + rowH * CGFloat(rows.count - 1)
        let idealTop = pillFrame.midY + (26 * z).rounded() + rowH / 2
        let y = expanded ? min(max(idealTop - h, visible.minY), max(visible.minY, visible.maxY - h)) : min(max(pillFrame.maxY - h, visible.minY), visible.maxY - h)
        let frame = NSRect(x: pillFrame.minX, y: y, width: pillFrame.width, height: h)
        let needsLayout = frame.size != panel.frame.size || header.isHidden == expanded || renderedZoom != z
        if panel.frame != frame { panel.setFrame(frame, display: true) }
        header.isHidden = !expanded
        if expanded {
            let amountText: String
            if let total = rawDailyTotal[provider] {
                amountText = total.display
            } else if daily != nil {
                let sum = chats.compactMap { daily?[$0.id]?.cost }.reduce(0, +)
                amountText = formattedCost(sum, pending: false)
            } else {
                amountText = "…"
            }
            let count = rawDailyCount[provider] ?? 0
            let suffix = count > 0 ? "  today · \(count)" : "  today"
            let fullText = notice.flatMap { $0.until > Date() ? $0.text : nil } ?? (amountText + suffix)
            if headerText.stringValue != fullText || renderedZoom != z {
                let text = NSMutableAttributedString(string: fullText, attributes: [
                    .font: NSFont.systemFont(ofSize: 11.5 * z, weight: .medium),
                    .foregroundColor: NSColor(srgbRed: 0.77, green: 0.86, blue: 0.98, alpha: 0.78)])
                let leadLen = min((fullText as NSString).length, (amountText as NSString).length)
                text.addAttributes([
                    .font: NSFont.monospacedDigitSystemFont(ofSize: 14.5 * z, weight: .bold),
                    .foregroundColor: NSColor.white
                ], range: NSRange(location: 0, length: leadLen))
                headerText.attributedStringValue = text
            }
        }
        if needsLayout || displayedRows != rows || renderedOrder != order {
            while lines.count < rows.count {
                let view = ChatLine()
                dragSurface.addSubview(view)
                lines.append(view)
            }
            for (index, line) in lines.enumerated() {
                line.isHidden = index >= rows.count
                if !line.isHidden {
                    line.show(rows[index], zoom: z)
                    line.label.openSession = { [weak self, weak line] in
                        guard let self, let line, !line.isHidden, self.rowChats.indices.contains(index) else { return }
                        self.openChat(RowTarget(part: .title, revision: self.revision, chat: self.rowChats[index]))
                    }
                    line.frame = NSRect(x: 10 * z, y: expanded ? h - 26 * z - rowH * CGFloat(index + 1) : h - (pillFrame.height + rowH) / 2 - rowH * CGFloat(index),
                                        width: frame.width - 19 * z, height: rowH)
                }
            }
            header.frame = NSRect(x: 10 * z, y: h - 26 * z, width: frame.width - 16 * z, height: 20 * z)
            if expanded { positionHeader(header.frame.width, z) }
            displayedRows = rows
            renderedZoom = z
            renderedOrder = order
        }
        rowChats = chats
        updateCostDetail(chats, provider: provider, expanded: expanded)
        if provider == "claude" {
            let pool = scope.map { id in [RecentChat(id: id, title: currentTitle, updated: recentChats.first { $0.id == id }?.updated)] + others } ?? others
            let candidates = pool.filter {
                max($0.updated ?? 0, lifetime?[$0.id]?.ended ?? 0) >= now - 3600
            }
            let oldest = candidates.min {
                (spending[provider + "/" + $0.id]?.time ?? .distantPast) <
                (spending[provider + "/" + $1.id]?.time ?? .distantPast)
            }
            if let oldest { _ = requestSpend(provider, chat: oldest) }
        }
    }

    func updateCostDetail(_ chats: [RecentChat], provider: String, expanded: Bool) {
        let lockedIndex = lockedDetail.flatMap { locked in chats.firstIndex { $0.id == locked.chat.id } }
        let mouse = NSEvent.mouseLocation
        let inDetailOrGap = detailPanel.isVisible && detailPanel.frame.insetBy(dx: -6, dy: -12).contains(mouse)

        var hoveredTokenIndex: Int?
        var hoveredPriceIndex: Int?
        if expanded && lockedIndex == nil {
            for i in chats.indices where i < lines.count {
                let line = lines[i]
                let point = line.convert(panel.mouseLocationOutsideOfEventStream, from: nil)
                if line.bars.frame.insetBy(dx: -2, dy: -2).contains(point) {
                    hoveredTokenIndex = i
                    hoveredDetail = RowTarget(part: .tokens, revision: revision, chat: chats[i])
                    detailGraceUntil = Date().addingTimeInterval(0.32)
                    break
                } else if line.price.frame.insetBy(dx: -2, dy: -2).contains(point) {
                    hoveredPriceIndex = i
                    hoveredDetail = RowTarget(part: .price, revision: revision, chat: chats[i])
                    detailGraceUntil = Date().addingTimeInterval(0.32)
                    break
                }
            }
            if hoveredTokenIndex == nil && hoveredPriceIndex == nil {
                if inDetailOrGap {
                    detailGraceUntil = Date().addingTimeInterval(0.24)
                }
                if (inDetailOrGap || collapseTimer != nil || Date() < detailGraceUntil), let prev = hoveredDetail,
                   let idx = chats.firstIndex(where: { $0.id == prev.chat.id }) {
                    if prev.part == .tokens { hoveredTokenIndex = idx } else { hoveredPriceIndex = idx }
                } else {
                    hoveredDetail = nil
                    detailGraceUntil = .distantPast
                }
            }
        }

        let activeTokenIndex = lockedIndex != nil ? (lockedDetail?.part == .tokens ? lockedIndex : nil) : hoveredTokenIndex
        for (i, line) in lines.enumerated() {
            let hidden = i != activeTokenIndex
            if hidden != line.tokenLabel.isHidden { line.tokenLabel.isHidden = hidden; line.needsLayout = true }
        }
        guard expanded, let index = lockedIndex ?? hoveredTokenIndex ?? hoveredPriceIndex, index < chats.count else {
            detailPanel.orderOut(nil)
            return
        }
        let chat = chats[index]
        guard chat.id != "__idle__" else {
            detailPanel.orderOut(nil)
            return
        }
        let todayStats = dailyReports[provider]?[chat.id]
        let lifetimeStats = reports[provider]?[chat.id]
        let detail = tokenDetails[provider + "/" + chat.id]?.detail
        if index == activeTokenIndex {
            let line = lines[index]
            let inline = inlineTokens(detail, helpers: helpers(provider, chat.id), loading: detailPending.contains(provider + "/" + chat.id))
            if line.tokenLabel.stringValue != inline { line.tokenLabel.stringValue = inline; line.needsLayout = true }
        }
        let isPinnedDetail = lockedIndex != nil
        let content: CostBreakdown
        if index == activeTokenIndex {
            content = CostBreakdown.tokens(detail, pinned: isPinnedDetail)
        } else {
            let spend = provider == "claude" ? requestSpend(provider, chat: chat) : activity[provider]?[chat.id]
            let lifetimeText = lifetimeStats?.displayCost ?? formattedCost(nil, pending: reports[provider] == nil)
            content = CostBreakdown.estimate(
                amount: displayedRows[index].amount,
                lifetime: lifetimeText,
                stats: todayStats,
                model: detail?.model,
                spend: spend,
                helpers: helpers(provider, chat.id),
                contextTokens: detail?.context,
                subagentsClickable: provider == "codex",
                now: Date().timeIntervalSince1970,
                pinned: isPinnedDetail
            )
        }
        let visible = panel.screen?.visibleFrame ?? NSScreen.main?.visibleFrame ?? panel.frame
        let width = min(max(panel.frame.width, 336 * zoom), visible.width)
        let contentH = breakdown.show(content, width: width, zoom: zoom)
        let maxH = max(120, visible.height - 16)
        let h = min(contentH, maxH)
        let belowY = panel.frame.minY - h - 4
        let aboveY = panel.frame.maxY + 4
        let y: CGFloat
        if belowY >= visible.minY {
            y = belowY
        } else if aboveY + h <= visible.maxY {
            y = aboveY
        } else {
            y = max(visible.minY, visible.maxY - h)
        }
        let frame = NSRect(x: min(panel.frame.minX, visible.maxX - width), y: y, width: width, height: h)
        if detailPanel.frame != frame { detailPanel.setFrame(frame, display: true) }
        detailScroll.frame = detailSurface.bounds
        detailScroll.hasVerticalScroller = contentH > h + 1
        if !detailPanel.isVisible { detailPanel.orderFrontRegardless() }
    }

    func target(at point: CGPoint) -> RowTarget? {
        guard let i = lines.indices.first(where: { !lines[$0].isHidden && lines[$0].frame.contains(point) }),
              rowChats.indices.contains(i) else { return nil }
        let line = lines[i]
        let local = line.convert(point, from: dragSurface)
        let part: RowPart = line.bars.frame.insetBy(dx: -2, dy: -2).contains(local) ? .tokens :
            (line.price.frame.contains(local) ? .price : .title)
        return RowTarget(part: part, revision: revision, chat: rowChats[i])
    }

    @objc func tick() {
        refreshDailySummary()
        guard !hudHidden,
              let app = NSWorkspace.shared.frontmostApplication,
              let id = app.bundleIdentifier, [codex, agy, claude].contains(id),
              AXIsProcessTrusted(), let s = surfaceReader.surface(app) else {
            setActive(nil); return
        }
        if !UserDefaults.standard.bool(forKey: "accessibilityAvailable") {
            UserDefaults.standard.set(true, forKey: "accessibilityAvailable")
        }
        guard let route = s.route else { setActive(nil); return }
        let provider = id == codex ? "codex" : (id == agy ? "antigravity" : "claude")
        let key = provider + "/" + route
        setActive(key)
        let longest = fitTitles ? ([currentTitle] + recentChats.map(\.title)).map {
            ($0 as NSString).size(withAttributes: [.font: NSFont.systemFont(ofSize: 12.5, weight: .bold)]).width
        }.max() ?? 0 : 0
        let width = min(max(preferredWidth(), longest + 115) * zoom, s.frame.width - 12)
        let top = (NSScreen.screens.first?.frame.maxY ?? 0) - s.frame.minY - 10
        let height = (32 * zoom).rounded()
        let anchor = CGPoint(x: targetX(s, width: width), y: top - height)
        let pref = "dragOffset." + id
        let offset = UserDefaults.standard.dictionary(forKey: pref) as? [String: Double]
        let hostTop = top + 10
        func bounded(_ point: CGPoint, w: CGFloat = width) -> CGPoint {
            CGPoint(x: min(max(point.x, s.frame.minX), s.frame.maxX - w),
                    y: max(min(point.y, hostTop - height), hostTop - s.frame.height))
        }
        let origin = bounded(CGPoint(x: anchor.x + (offset?["x"] ?? 0), y: anchor.y + (offset?["y"] ?? 0)))
        let frame = NSRect(origin: origin, size: NSSize(width: width, height: height))
        pillFrame = frame
        dragSurface.pillOrigin = frame.origin
        dragSurface.zoom = zoom
        if scope == nil && !idleSurface, panel.frame != frame { panel.setFrame(frame, display: true) }
        dragSurface.moveTo = { [weak self] point in
            guard let self, self.active == key,
                  NSWorkspace.shared.frontmostApplication?.bundleIdentifier == id else { return }
            let destination = bounded(point)
            self.pillFrame.origin = destination
            self.dragSurface.pillOrigin = destination
            self.panel.setFrameOrigin(destination)
            UserDefaults.standard.set(["x": destination.x - anchor.x, "y": destination.y - anchor.y], forKey: pref)
        }
        dragSurface.resizeToWidth = { [weak self] baseWidth, rightEdge in
            guard let self, self.active == key,
                  NSWorkspace.shared.frontmostApplication?.bundleIdentifier == id else { return }
            self.fitTitles = false
            UserDefaults.standard.set(false, forKey: "fitTitles")
            UserDefaults.standard.set(Double(baseWidth), forKey: "pillWidth")
            let pixelW = min(baseWidth * self.zoom, s.frame.width - 12)
            let newAnchorX = targetX(s, width: pixelW)
            let desiredX = rightEdge - pixelW
            let dest = bounded(CGPoint(x: desiredX, y: self.pillFrame.origin.y), w: pixelW)
            self.pillFrame = NSRect(x: dest.x, y: dest.y, width: pixelW, height: height)
            self.dragSurface.pillOrigin = dest
            UserDefaults.standard.set(["x": dest.x - newAnchorX, "y": dest.y - anchor.y], forKey: pref)
            self.updateHover()
        }
        updateIdentity(provider: provider, route: route, appID: id)
        updateReport(provider)
        updateHover()
    }
}
