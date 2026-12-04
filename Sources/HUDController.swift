import AppKit
import ApplicationServices

final class Controller: NSObject, NSApplicationDelegate {
    let panel = NSPanel(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel],
                        backing: .buffered, defer: false)
    let dragSurface = DragSurface()
    let header = NSView(), controls = NSView(), headerText = NSTextField(labelWithString: "")
    let detailPanel = NSPanel(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
    let detailUsage = NSTextField(labelWithString: ""), detailCalls = NSTextField(labelWithString: "")
    let detailTokens = NSTextField(labelWithString: ""), detailSpend = NSTextField(wrappingLabelWithString: "")
    let tokenTrack = NSView(), inputFill = NSView()
    var lines: [ChatLine] = []
    var currentTitle = ""
    var rowChats: [RecentChat] = []
    var tokenDetails: [String: (time: Date, detail: TokenDetail?)] = [:]
    var detailPending = Set<String>()
    var notice: (text: String, until: Date)?
    var navigationTicket = 0
    var lastPickerShortcut = Date.distantPast
    var pinned = false, todayPrices = false, fitTitles = false
    var scopeButton = NSButton(title: "", target: nil, action: nil)
    var pillFrame = CGRect.zero
    var suppressHover = false, showAll = false
    var order = SessionOrder.recent, renderedOrder = SessionOrder.recent
    var lockedDetail: RowTarget?
    var spending: [String: (time: Date, value: SpendDetail?)] = [:]
    var spendInFlight = false
    var activity: [String: [String: SpendDetail]] = [:]
    var renderedZoom: CGFloat = 0
    var zoomSteps = min(4, max(-2, UserDefaults.standard.integer(forKey: "listZoomSteps")))
    var dailyReports: [String: [String: Usage]] = [:]
    var displayedRows: [DisplayRow] = []
    var recentChats: [RecentChat] = []
    var nextList = Date.distantPast
    var pendingList: Int?
    let surfaceReader = SurfaceReader()
    var active: String?, scope: String?
    var revision = 0, pendingIdentity: Int?
    var nextIdentity = Date.distantPast
    var reports: [String: [String: Usage]] = [:]
    var reportTime: [String: Date] = [:]
    var reportPending = Set<String>()
    var activeProvider: String? { active?.components(separatedBy: "/").first }
    var statusItem: NSStatusItem?
    func applicationDidFinishLaunching(_ note: Notification) {
        NSApp.setActivationPolicy(.accessory)
        let name = Bundle.main.object(forInfoDictionaryKey: "CFBundleDisplayName") as? String ?? "Session HUD"
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
        item.button?.image = NSImage(systemSymbolName: "gauge.medium", accessibilityDescription: name)
        if item.button?.image == nil { item.button?.title = "Σ" }
        item.button?.toolTip = name
        let menu = NSMenu()
        menu.addItem(withTitle: name, action: nil, keyEquivalent: "")
        menu.addItem(withTitle: "Open Accessibility Settings…", action: #selector(openPermissions), keyEquivalent: "").target = self
        menu.addItem(withTitle: "Quit " + name, action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        item.menu = menu
        statusItem = item
        configurePanels()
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
        tick()
    }

    func configurePanels() {
        panel.backgroundColor = .clear
        panel.isOpaque = false
        panel.hasShadow = true
        panel.level = .floating
        panel.becomesKeyOnlyIfNeeded = true
        panel.hidesOnDeactivate = false
        panel.collectionBehavior = [.moveToActiveSpace, .fullScreenAuxiliary, .ignoresCycle]
        let bg = dragSurface
        bg.wantsLayer = true
        bg.material = .hudWindow
        bg.blendingMode = .behindWindow
        bg.state = .active
        bg.appearance = NSAppearance(named: .vibrantDark)
        bg.layer?.borderColor = NSColor.white.withAlphaComponent(0.22).cgColor
        bg.layer?.borderWidth = 1
        bg.layer?.cornerRadius = 8
        bg.layer?.masksToBounds = true
        panel.contentView = bg
        detailPanel.isOpaque = false
        detailPanel.backgroundColor = .clear
        detailPanel.hasShadow = true
        detailPanel.level = .floating
        detailPanel.hidesOnDeactivate = false
        detailPanel.ignoresMouseEvents = true
        detailPanel.collectionBehavior = panel.collectionBehavior
        let detail = NSVisualEffectView()
        detail.material = .hudWindow
        detail.blendingMode = .behindWindow
        detail.state = .active
        detail.appearance = bg.appearance
        detail.wantsLayer = true
        detail.layer?.cornerRadius = 8
        detail.layer?.masksToBounds = true
        detailPanel.contentView = detail
        detailUsage.textColor = .white
        detailTokens.textColor = .white
        detailSpend.textColor = NSColor.white.withAlphaComponent(0.85)
        detailCalls.textColor = .systemMint
        detailCalls.alignment = .right
        for view in [detailUsage, detailCalls, detailTokens, detailSpend, tokenTrack] { detail.addSubview(view) }
        tokenTrack.wantsLayer = true
        tokenTrack.layer?.backgroundColor = NSColor.systemPurple.cgColor
        inputFill.wantsLayer = true
        inputFill.layer?.backgroundColor = NSColor.systemCyan.cgColor
        tokenTrack.addSubview(inputFill)
        configureHeader()
        header.isHidden = true
        bg.addSubview(header)
        dragSurface.rowAt = { [weak self] in self?.target(at: $0) }
        dragSurface.openRow = { [weak self] in self?.openChat($0) }
        dragSurface.zoomBy = { [weak self] in self?.changeZoom($0) }
        dragSurface.hoverChanged = { [weak self] in self?.updateHover() }
    }

    @objc func openPermissions() {
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility") {
            NSWorkspace.shared.open(url)
        }
    }

    func updateHover() {
        guard let scope, let provider = activeProvider, !pillFrame.isEmpty else { return }
        let inside = panel.frame.contains(NSEvent.mouseLocation)
        if !inside { suppressHover = false }
        if let lockedDetail, lockedDetail.chat.id != scope && !recentChats.contains(where: { $0.id == lockedDetail.chat.id }) {
            self.lockedDetail = nil
        }
        let expanded = (inside || pinned || lockedDetail != nil) && !suppressHover && !dragSurface.dragging && panel.isVisible
        if expanded { refreshList(provider) }
        let daily = dailyReports[provider]
        let prices = reports[provider]
        let displayedPrices = todayPrices ? daily : prices
        let current = recentChats.first { $0.id == scope }
        let selected = RecentChat(id: scope, title: currentTitle, updated: current?.updated)
        let now = Date().timeIntervalSince1970
        let candidates = recentChats.filter { $0.id != scope }
        var others = candidates
        if provider == "claude" {
            let candidates = ([selected] + others).filter {
                max($0.updated ?? 0, prices?[$0.id]?.ended ?? 0) >= now - 3600
            }
            let oldest = candidates.min {
                (spending[provider + "/" + $0.id]?.time ?? .distantPast) <
                (spending[provider + "/" + $1.id]?.time ?? .distantPast)
            }
            if let oldest { _ = requestSpend(provider, chat: oldest) }
        }
        func metrics(_ id: String) -> SpendDetail? {
            spending[provider + "/" + id]?.value ?? activity[provider]?[id]
        }
        if expanded && !showAll {
            others = candidates.filter { chat in
                daily?[chat.id] != nil || (metrics(chat.id)?.recentCost(seconds: 300, now: now) ?? 0) > 0 ||
                chat.updated.map { Calendar.current.isDateInToday(Date(timeIntervalSince1970: $0)) } == true
            }
        }
        if order == .activity && expanded {
            others.sort { a, b in
                let left = metrics(a.id)?.recentCost(seconds: 300, now: now) ?? 0
                let right = metrics(b.id)?.recentCost(seconds: 300, now: now) ?? 0
                return left == right ? (a.updated ?? 0) > (b.updated ?? 0) : left > right
            }
        } else if order == .cost {
            others.sort { a,b in
                let left = displayedPrices?[a.id]?.cost ?? -1, right = displayedPrices?[b.id]?.cost ?? -1
                return left == right ? (a.updated ?? 0) > (b.updated ?? 0) : left > right
            }
        }
        let z = zoom
        let rowH = (20*z).rounded()
        let visible = panel.screen?.visibleFrame ?? NSScreen.main?.visibleFrame ?? pillFrame
        let capacity = max(1, Int((visible.height - 32*z)/rowH))
        let compact = SessionPresentation.compact(others, now: now, metrics: metrics)
        let chats = [selected] + (expanded ? Array(others.prefix(min(capacity-1,11))) : Array(compact.prefix(capacity-1)))
        let rows = chats.map { chat -> DisplayRow in
            let stats = displayedPrices?[chat.id]
            let amount = formattedCost(stats?.cost, pending: displayedPrices == nil)
            let age = chat.updated.map { max(0, Date().timeIntervalSince1970 - $0) }
            let strength = age.map { secs in [300.0, 900, 3600, 86400].filter { secs < $0 }.count } ?? 0
            let activity = age.map { "Last active " + RelativeDateTimeFormatter().localizedString(fromTimeInterval: -$0) } ?? "Activity time unavailable"
            return DisplayRow(amount: amount, title: chat.title, tooltip: usageTip(stats, amount: amount),
                              current: chat.id == scope, strength: strength, agentCount: helpers(provider, chat.id).filter { !$0.reviewer }.count, activity: activity)
        }
        let h = expanded ? (32*z).rounded()+rowH*CGFloat(rows.count) : pillFrame.height + rowH * CGFloat(rows.count-1)
        let idealTop = pillFrame.midY + (26*z).rounded() + rowH/2
        let y = expanded ? min(max(idealTop - h, visible.minY), max(visible.minY, visible.maxY-h)) : min(max(pillFrame.maxY-h, visible.minY), visible.maxY-h)
        let frame = NSRect(x:pillFrame.minX, y:y, width:pillFrame.width, height:h)
        let needsLayout = frame.size != panel.frame.size || header.isHidden == expanded || renderedZoom != z
        if panel.frame != frame { panel.setFrame(frame, display: true) }
        header.isHidden = !expanded
        if expanded {
            func total(_ report: [String: Usage]?) -> String {
                guard let report else { return "…" }
                let values = chats.compactMap { report[$0.id]?.cost }
                guard !values.isEmpty else { return "—" }
                return formattedCost(values.reduce(0,+), pending: false)
            }
            let today = total(daily)
            let totals = today + " / " + total(prices)
            let totalText = notice.flatMap { $0.until > Date() ? $0.text : nil } ?? totals
            if headerText.stringValue != totalText || renderedZoom != z || (scopeButton.state == .on) != todayPrices {
                let text = NSMutableAttributedString(string: totalText, attributes: [
                    .font: NSFont.systemFont(ofSize: 12.5*z, weight: .semibold),
                    .foregroundColor: NSColor(srgbRed: 0.77, green: 0.86, blue: 0.98, alpha: 0.77)])
                text.addAttribute(.font, value: NSFont.systemFont(ofSize: 14.5*z, weight: .bold),
                                  range: NSRange(location: 0, length: min((totalText as NSString).length, (today as NSString).length)))
                if totalText == totals {
                    let selected = todayPrices ? NSRange(location: 0,length: (today as NSString).length) :
                        NSRange(location: (today as NSString).length+3, length: (total(prices) as NSString).length)
                    text.addAttribute(.foregroundColor, value: NSColor.white, range: selected)
                }
                scopeButton.state = todayPrices ? .on : .off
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
                    line.frame = NSRect(x: 10*z, y: expanded ? h-26*z-rowH*CGFloat(index+1) : h-(pillFrame.height+rowH)/2-rowH*CGFloat(index),
                                        width: frame.width-19*z, height: rowH)
                }
            }
            header.frame = NSRect(x: 10*z, y:h-26*z, width:frame.width-16*z, height:20*z)
            if expanded { positionHeader(header.frame.width, z) }
            displayedRows = rows
            renderedZoom = z
            renderedOrder = order
        }
        rowChats = chats
        updateCostDetail(chats, provider: provider, expanded: expanded)
    }

    func updateCostDetail(_ chats: [RecentChat], provider: String, expanded: Bool) {
        let lockedIndex = lockedDetail.flatMap { locked in chats.firstIndex { $0.id == locked.chat.id } }
        let hovered = lockedIndex != nil ? (lockedDetail?.part == .tokens ? lockedIndex : nil) : expanded ? lines.indices.first(where: { i in
            guard i < chats.count else { return false }
            let line = lines[i]
            let point = line.convert(panel.mouseLocationOutsideOfEventStream, from: nil)
            return line.bars.frame.insetBy(dx: -2, dy: -2).contains(point)
        }) : nil
        for (i,line) in lines.enumerated() {
            let hidden = i != hovered
            if hidden != line.tokenLabel.isHidden { line.tokenLabel.isHidden = hidden; line.needsLayout = true }
        }
        guard expanded, let index = lockedIndex ?? lines.indices.first(where: { index in
            guard index < chats.count else { return false }
            let row = lines[index]
            let point = row.convert(panel.mouseLocationOutsideOfEventStream, from: nil)
            return row.price.frame.contains(point) || index == hovered
        }) else {
            detailPanel.orderOut(nil)
            return
        }
        let chat = chats[index]
        let stats = (todayPrices ? dailyReports : reports)[provider]?[chat.id]
        let detail = requestDetail(provider, chat: chat)
        if index == hovered {
            let line = lines[index]
            let inline = inlineTokens(detail, helpers: helpers(provider, chat.id), loading: detailPending.contains(provider + "/" + chat.id))
            if line.tokenLabel.stringValue != inline { line.tokenLabel.stringValue = inline; line.needsLayout = true }
        }
        let spend = provider == "claude" && index != hovered ? requestSpend(provider, chat: chat) : activity[provider]?[chat.id]
        let z = zoom, width = panel.frame.width
        var notes: [String] = []
        if index != hovered {
            let today = formattedCost(dailyReports[provider]?[chat.id]?.cost, pending: dailyReports[provider] == nil)
            let overall = formattedCost(reports[provider]?[chat.id]?.cost, pending: reports[provider] == nil)
            notes.append("Today " + today + "   ·   Overall " + overall)
            if let model = detail?.model, !model.isEmpty { notes.append(model) }
            if let avg = spend?.average, let peak = spend?.peak, let last = spend?.last, let unit = spend?.unit {
                notes.append("Lifetime " + unit + " · avg " + formattedCost(avg, pending: false) +
                             " · peak " + formattedCost(peak, pending: false) + " · last " + formattedCost(last, pending: false))
            }
            if let cached = stats?.cacheReadTokens, let written = stats?.cacheWriteTokens {
                notes.append("Cache · " + cached.formatted() + " read · " + written.formatted() + " written")
            }
            if let spend, spend.recent != nil {
                let now = Date().timeIntervalSince1970
                let five = formattedCost(spend.recentCost(seconds: 300, now: now), pending: false)
                let hour = formattedCost(spend.recentCost(seconds: 3600, now: now), pending: false)
                notes.append("Last 5m / 1h   " + five + " / " + hour)
            }
            notes += SessionPresentation.helperNotes(helpers(provider, chat.id))

        }
        let extra = CGFloat(notes.count)*18*z
        let h = 66*z + extra
        let content = detailPanel.contentView!
        let inset = 12*z
        let maxWidth = max(1, width-2*inset)
        let fraction: CGFloat
        if let input = stats?.inputTokens, let output = stats?.outputTokens, input > 0 || output > 0 {
            fraction = CGFloat(input)/(CGFloat(input)+CGFloat(output))
            detailTokens.stringValue = "● In  " + input.formatted() + "      ● Out  " + output.formatted()
        } else {
            fraction = 0
            detailTokens.stringValue = "Token counts unavailable"
        }
        if index == hovered {
            detailUsage.stringValue = detail?.context.map { $0.formatted() + " input tokens" } ?? "Latest input unavailable"
            detailCalls.stringValue = "Latest request"
            detailTokens.stringValue = detail?.model ?? "Model unavailable"
        } else {
            detailUsage.stringValue = (todayPrices ? "Today’s estimate  " : "Session estimate  ") + displayedRows[index].amount
            detailCalls.stringValue = stats?.calls.map { "\($0.formatted()) calls" } ?? ""
        }
        let y = panel.frame.minY - h - 4
        let visible = panel.screen?.visibleFrame ?? panel.frame
        let frame = NSRect(x: panel.frame.minX, y: y >= visible.minY ? y : min(panel.frame.maxY + 4, visible.maxY-h),
                           width: width, height: h)
        if detailPanel.frame != frame { detailPanel.setFrame(frame, display: true) }
        detailUsage.font = .systemFont(ofSize: 12.5*z, weight: .bold)
        detailCalls.font = .systemFont(ofSize: 12*z, weight: .semibold)
        detailTokens.font = .systemFont(ofSize: 12*z, weight: .semibold)
        detailUsage.frame = NSRect(x: inset, y: h-24*z, width: maxWidth*0.68, height: 18*z)
        detailCalls.frame = NSRect(x: inset+maxWidth*0.68, y: h-24*z, width: maxWidth*0.32, height: 18*z)
        detailTokens.frame = NSRect(x: inset, y: 6*z + extra, width: maxWidth, height: 19*z)
        tokenTrack.frame = NSRect(x: inset, y: 31*z + extra, width: maxWidth, height: 4*z)
        tokenTrack.isHidden = index == hovered || stats?.inputTokens == nil || stats?.outputTokens == nil
        inputFill.frame = NSRect(x: 0, y: 0, width: maxWidth*fraction, height: 4*z)
        detailSpend.font = .systemFont(ofSize: 11.5*z, weight: .medium)
        detailSpend.stringValue = notes.joined(separator: "\n")
        detailSpend.frame = NSRect(x: inset, y: 5*z, width: maxWidth, height: extra)
        detailSpend.isHidden = notes.isEmpty
        content.needsDisplay = true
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
        guard let app = NSWorkspace.shared.frontmostApplication,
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
        let width = min(max(preferredWidth(), longest+115)*zoom, s.frame.width - 12)
        let top = (NSScreen.screens.first?.frame.maxY ?? 0) - s.frame.minY - 10
        let height = (32*zoom).rounded()
        let anchor = CGPoint(x: targetX(s, width: width), y: top - height)
        let pref = "dragOffset." + id
        let offset = UserDefaults.standard.dictionary(forKey: pref) as? [String: Double]
        let hostTop = top + 10
        func bounded(_ point: CGPoint) -> CGPoint {
            CGPoint(x: min(max(point.x, s.frame.minX), s.frame.maxX - width),
                    y: max(min(point.y, hostTop - height), hostTop - s.frame.height))
        }
        let origin = bounded(CGPoint(x: anchor.x + (offset?["x"] ?? 0), y: anchor.y + (offset?["y"] ?? 0)))
        let frame = NSRect(origin: origin, size: NSSize(width: width, height: height))
        pillFrame = frame
        dragSurface.pillOrigin = frame.origin
        if scope == nil, panel.frame != frame { panel.setFrame(frame, display: true) }
        dragSurface.moveTo = { [weak self] point in
            guard let self, self.active == key,
                  NSWorkspace.shared.frontmostApplication?.bundleIdentifier == id else { return }
            let destination = bounded(point)
            self.pillFrame.origin = destination
            self.dragSurface.pillOrigin = destination
            self.panel.setFrameOrigin(destination)
            UserDefaults.standard.set(["x": destination.x - anchor.x, "y": destination.y - anchor.y], forKey: pref)
        }
        updateIdentity(provider: provider, route: route, appID: id)
        updateReport(provider)
        updateHover()
    }
}
