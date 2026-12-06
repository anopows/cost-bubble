import AppKit

struct BreakdownMetric: Equatable {
    let label: String
    let value: String
    init(_ label: String, _ value: String) { self.label = label; self.value = value }
}

struct CostSplit: Equatable {
    let uncached: Double
    let cached: Double
    let output: Double
    let subagents: Double
    var total: Double { uncached + cached + output + subagents }
}

struct HourlyBucket: Equatable {
    let start: Double
    let uncached: Double
    let cached: Double
    let output: Double
    let subagents: Double
    var total: Double { uncached + cached + output + subagents }
}

struct TokenBreakdown: Equatable {
    let tokens: Int?
    let contextWindow: Int?
    let cachedInput: Int?
    let freshInput: Int?
    let model: String?
    let tone: TokenTone?
    let badge: String?
    let tierThreshold: Int?
    let tierMultiplier: Double?
}

struct SubagentRow: Equatable {
    let id: String
    let role: String
    let model: String?
    let detail: String
    let clickable: Bool
}

struct CostBreakdown: Equatable {
    let title: String
    let total: String
    let model: String?
    var lifetime: String? = nil
    var pinned: Bool = false
    var windowDescription: String? = nil
    var tokenTone: TokenTone? = nil
    var tokenBadge: String? = nil
    var tokenSummary: TokenBreakdown? = nil
    var calls: String? = nil
    var burnHot: Bool = false
    var windows: [BreakdownMetric] = []
    var costSplit: CostSplit? = nil
    var cacheHitPercent: Int? = nil
    var cacheWarning: Bool = false
    var cacheMissOverhead: Double? = nil
    var tokens: [BreakdownMetric] = []
    var inputShare: Double? = nil
    var cache: [BreakdownMetric] = []
    var unit: String? = nil
    var turns: [Double] = []
    var buckets: [HourlyBucket] = []
    var drivers: [CostDriver] = []
    var rates: [BreakdownMetric] = []
    var subagents: [SubagentRow] = []
    var extraSubagents: BreakdownMetric? = nil
    var reviewSummary: BreakdownMetric? = nil
    var helpers: [BreakdownMetric] = []

    static func tokens(_ detail: TokenDetail?, pinned: Bool = false) -> Self {
        let tone = detail?.context != nil ? SessionPresentation.tokenTone(tokens: detail?.context) : nil
        let badge = detail?.context != nil ? SessionPresentation.tokenBadgeText(tokens: detail?.context) : nil
        var content = Self(
            title: "Context window",
            total: detail?.context?.formatted() ?? "—",
            model: detail?.model
        )
        content.pinned = pinned
        content.windowDescription = detail?.windowDescription ?? "Context window unavailable"
        content.tokenTone = tone
        content.tokenBadge = badge
        content.tokenSummary = TokenBreakdown(
            tokens: detail?.context,
            contextWindow: detail?.contextWindow,
            cachedInput: detail?.cachedInput,
            freshInput: detail?.freshInput,
            model: detail?.model,
            tone: tone,
            badge: badge,
            tierThreshold: detail?.tierThreshold,
            tierMultiplier: detail?.tierMultiplier
        )
        return content
    }

    static func estimate(amount: String, lifetime: String, stats: Usage?, model: String?,
                         spend: SpendDetail?, helpers: [SessionHelper], contextTokens: Int?,
                         subagentsClickable: Bool, now: Double, pinned: Bool = false) -> Self {
        var content = Self(title: "Today’s estimate", total: amount, model: model)
        content.lifetime = lifetime
        content.pinned = pinned
        content.calls = stats?.calls.map { "\($0.formatted()) " + ($0 == 1 ? "call" : "calls") }
        content.burnHot = spend?.isBurnHot(now: now) ?? false
        if let spend, spend.recent != nil {
            for (seconds, label) in [(300.0, "Last 5 min"), (3600.0, "Last hour")] {
                content.windows.append(.init(label, formattedCost(spend.recentCost(seconds: seconds, now: now), pending: false)))
            }
        }
        content.windows.append(.init("Lifetime", lifetime))
        content.cacheHitPercent = stats?.cacheHitPercent
        content.cacheWarning = stats?.cacheWarningPercent(contextTokens: contextTokens) != nil
        content.cacheMissOverhead = stats?.cacheMissOverhead

        let unc = stats?.uncachedCost ?? 0
        let cac = stats?.cachedCost ?? 0
        let out = stats?.outputCost ?? 0
        let sub = stats?.subagentCost ?? 0
        if unc + cac + out + sub > 0 {
            content.costSplit = CostSplit(uncached: unc, cached: cac, output: out, subagents: sub)
        }
        if stats?.inputTokens != nil || stats?.outputTokens != nil {
            content.tokens = [.init("Input", stats?.inputTokens?.formatted() ?? "—"),
                              .init("Output", stats?.outputTokens?.formatted() ?? "—")]
        }
        if let input = stats?.inputTokens, let output = stats?.outputTokens, input > 0 || output > 0 {
            content.inputShare = Double(input) / (Double(input) + Double(output))
        }
        if stats?.cacheReadTokens != nil || stats?.cacheWriteTokens != nil {
            content.cache = [.init("Cache read", stats?.cacheReadTokens?.formatted() ?? "—"),
                             .init("Cache written", stats?.cacheWriteTokens?.formatted() ?? "—")]
        }
        if let spend, let unit = spend.unit, let latest = spend.last, let average = spend.average, let peak = spend.peak {
            content.unit = unit == "turns" ? "Cost per turn" : "Cost per request"
            content.turns = spend.turns ?? []
            content.rates = [.init("Latest", formattedCost(latest, pending: false)),
                             .init("Average", formattedCost(average, pending: false)),
                             .init("Peak", formattedCost(peak, pending: false))]
        }
        if let rawBuckets = spend?.buckets {
            let bucketSec = 300.0
            let startTs = now - 12 * bucketSec
            var rebased = (0..<12).map { i in
                HourlyBucket(start: startTs + Double(i) * bucketSec, uncached: 0, cached: 0, output: 0, subagents: 0)
            }
            var anyNonZero = false
            for row in rawBuckets where row.count == 5 {
                let mid = row[0] + bucketSec * 0.5
                guard mid >= startTs && mid <= now + 60 else { continue }
                let idx = max(0, min(11, Int((mid - startTs) / bucketSec)))
                let unc = max(0, row[1]), cac = max(0, row[2]), out = max(0, row[3]), sub = max(0, row[4])
                if unc + cac + out + sub > 0 { anyNonZero = true }
                let prev = rebased[idx]
                rebased[idx] = HourlyBucket(start: prev.start,
                                            uncached: prev.uncached + unc,
                                            cached: prev.cached + cac,
                                            output: prev.output + out,
                                            subagents: prev.subagents + sub)
            }
            if anyNonZero { content.buckets = rebased }
        }
        content.drivers = Array((spend?.drivers ?? []).prefix(3))
        let (subRows, overflow) = SessionPresentation.subagentRows(helpers, clickable: subagentsClickable)
        content.subagents = subRows
        content.extraSubagents = overflow
        content.reviewSummary = SessionPresentation.reviewRow(helpers)
        content.helpers = SessionPresentation.helperRows(helpers)
        return content
    }
}

final class FlippedView: NSView {
    override var isFlipped: Bool { true }
}

final class DismissPinButton: NSView {
    override var isFlipped: Bool { true }
    var onClick: (() -> Void)?
    private var tracking: NSTrackingArea?
    private var hovered = false
    private var pressed = false

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.cornerRadius = 4
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilityLabel("Unpin breakdown")
        toolTip = "Unpin breakdown"
        updateBackground()
    }
    required init?(coder: NSCoder) { nil }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func hitTest(_ point: NSPoint) -> NSView? {
        let local = convert(point, from: superview)
        return bounds.contains(local) ? self : nil
    }

    override func accessibilityPerformPress() -> Bool {
        onClick?()
        return true
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeAlways, .inVisibleRect],
                                  owner: self, userInfo: nil)
        addTrackingArea(area)
        tracking = area
    }

    override func resetCursorRects() {
        super.resetCursorRects()
        addCursorRect(bounds, cursor: .pointingHand)
    }

    private func updateBackground() {
        if pressed {
            layer?.backgroundColor = NSColor.white.withAlphaComponent(0.24).cgColor
        } else if hovered {
            layer?.backgroundColor = NSColor.white.withAlphaComponent(0.16).cgColor
        } else {
            layer?.backgroundColor = NSColor.white.withAlphaComponent(0.08).cgColor
        }
    }

    override func mouseEntered(with event: NSEvent) { hovered = true; updateBackground() }
    override func mouseExited(with event: NSEvent) { hovered = false; pressed = false; updateBackground() }
    override func mouseDown(with event: NSEvent) { pressed = true; updateBackground() }
    override func mouseUp(with event: NSEvent) {
        let wasPressed = pressed
        pressed = false
        updateBackground()
        let pt = convert(event.locationInWindow, from: nil)
        if wasPressed && bounds.contains(pt) { onClick?() }
    }
}

final class BucketColumnView: NSView {
    override var isFlipped: Bool { true }
    var onHover: ((Bool) -> Void)?
    private var tracking: NSTrackingArea?

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeAlways, .inVisibleRect],
                                  owner: self, userInfo: nil)
        addTrackingArea(area)
        tracking = area
    }

    override func mouseEntered(with event: NSEvent) {
        layer?.backgroundColor = NSColor.white.withAlphaComponent(0.08).cgColor
        onHover?(true)
    }

    override func mouseExited(with event: NSEvent) {
        layer?.backgroundColor = nil
        onHover?(false)
    }
}

final class ClickableSubagentRow: NSView {
    override var isFlipped: Bool { true }
    var onClick: (() -> Void)?
    let clickable: Bool
    private var tracking: NSTrackingArea?
    private var hovered = false
    private var pressed = false

    init(frame: NSRect, clickable: Bool, accessibilityTitle: String) {
        self.clickable = clickable
        super.init(frame: frame)
        wantsLayer = true
        layer?.cornerRadius = 4
        setAccessibilityElement(clickable)
        if clickable {
            setAccessibilityRole(.button)
            setAccessibilityLabel(accessibilityTitle)
        }
    }
    required init?(coder: NSCoder) { nil }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { clickable }

    override func hitTest(_ point: NSPoint) -> NSView? {
        guard clickable else { return super.hitTest(point) }
        let local = convert(point, from: superview)
        return bounds.contains(local) ? self : nil
    }

    override func accessibilityPerformPress() -> Bool {
        guard clickable, let onClick else { return false }
        onClick()
        return true
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        guard clickable else { return }
        let area = NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeAlways, .inVisibleRect],
                                  owner: self, userInfo: nil)
        addTrackingArea(area)
        tracking = area
    }

    override func resetCursorRects() {
        super.resetCursorRects()
        if clickable { addCursorRect(bounds, cursor: .pointingHand) }
    }

    private func updateBackground() {
        guard clickable else { layer?.backgroundColor = nil; return }
        if pressed {
            layer?.backgroundColor = NSColor.white.withAlphaComponent(0.18).cgColor
        } else if hovered {
            layer?.backgroundColor = NSColor.white.withAlphaComponent(0.10).cgColor
        } else {
            layer?.backgroundColor = nil
        }
    }

    override func mouseEntered(with event: NSEvent) {
        hovered = true
        updateBackground()
    }

    override func mouseExited(with event: NSEvent) {
        hovered = false
        pressed = false
        updateBackground()
    }

    override func mouseDown(with event: NSEvent) {
        guard clickable else { super.mouseDown(with: event); return }
        pressed = true
        updateBackground()
    }

    override func mouseUp(with event: NSEvent) {
        guard clickable else { super.mouseUp(with: event); return }
        let wasPressed = pressed
        pressed = false
        updateBackground()
        let pt = convert(event.locationInWindow, from: nil)
        if wasPressed && bounds.contains(pt) { onClick?() }
    }
}

private let clockTimeFormatter: DateFormatter = {
    let f = DateFormatter()
    f.dateFormat = "HH:mm"
    return f
}()

private func formattedClockTime(_ ts: Double?) -> String? {
    guard let ts, ts > 0 else { return nil }
    return clockTimeFormatter.string(from: Date(timeIntervalSince1970: ts))
}

// Rebuild the text fields only when their content, available width or zoom changes.
// Native labels preserve the exact values for accessibility.
final class BreakdownView: NSView {
    override var isFlipped: Bool { true }
    var onSelectSubagent: ((String) -> Void)?
    var onDismiss: (() -> Void)?
    private(set) var content: CostBreakdown?
    private var lastWidth: CGFloat = 0
    private var lastZoom: CGFloat = 0

    func show(_ next: CostBreakdown, width: CGFloat, zoom z: CGFloat) -> CGFloat {
        if content == next && lastWidth == width && lastZoom == z { return frame.height }
        content = next
        lastWidth = width
        lastZoom = z
        subviews.forEach { $0.removeFromSuperview() }
        let w = width / z, inset: CGFloat = 14, inner = w - 2 * inset
        let quiet = NSColor(white: 0.68, alpha: 1)
        let dim = NSColor(white: 0.50, alpha: 1)
        let ink = NSColor(white: 0.96, alpha: 1)
        let cyan = NSColor(srgbRed: 0.22, green: 0.74, blue: 0.97, alpha: 1)
        let emerald = NSColor(srgbRed: 0.20, green: 0.83, blue: 0.60, alpha: 1)
        let purple = NSColor(srgbRed: 0.75, green: 0.56, blue: 1.0, alpha: 1)
        let amber = NSColor(srgbRed: 0.98, green: 0.75, blue: 0.14, alpha: 1)
        let orange = NSColor(srgbRed: 0.98, green: 0.57, blue: 0.24, alpha: 1)
        let softAmber = NSColor(srgbRed: 0.99, green: 0.73, blue: 0.45, alpha: 1)
        var y: CGFloat = 10

        @discardableResult
        func text(_ value: String, _ x: CGFloat, _ top: CGFloat, _ length: CGFloat, _ size: CGFloat,
                  _ weight: NSFont.Weight, _ color: NSColor, right: Bool = false, center: Bool = false,
                  digits: Bool = false, label: String? = nil, caption: Bool = false,
                  in parent: NSView? = nil) -> NSTextField {
            let field = NSTextField(labelWithString: value)
            field.font = digits ? .monospacedDigitSystemFont(ofSize: size * z, weight: weight)
                                : .systemFont(ofSize: size * z, weight: weight)
            field.textColor = color
            field.alignment = right ? .right : (center ? .center : .left)
            field.lineBreakMode = .byTruncatingTail
            field.maximumNumberOfLines = 1
            field.frame = NSRect(x: x * z, y: top * z, width: max(0, length) * z, height: ceil((size + 5) * z))
            if caption { field.setAccessibilityElement(false) }
            if let label { field.setAccessibilityLabel(label + ", " + value) }
            (parent ?? self).addSubview(field)
            return field
        }
        func strip(_ x: CGFloat, _ top: CGFloat, _ length: CGFloat, _ height: CGFloat, _ color: NSColor,
                   radius: CGFloat = 0, in parent: NSView? = nil) {
            guard length > 0 && height > 0 else { return }
            let view = FlippedView(frame: NSRect(x: x * z, y: top * z, width: length * z, height: height * z))
            view.wantsLayer = true
            view.layer?.backgroundColor = color.cgColor
            if radius > 0 { view.layer?.cornerRadius = radius * z }
            view.setAccessibilityElement(false)
            (parent ?? self).addSubview(view)
        }
        func divider(_ topGap: CGFloat = 6, _ bottomGap: CGFloat = 8) {
            y += topGap
            strip(inset, y, inner, 1, NSColor(white: 1, alpha: 0.12))
            y += bottomGap
        }
        @discardableResult
        func pill(_ title: String, dotColor: NSColor, textColor: NSColor, bgColor: NSColor,
                  rightEdge: CGFloat, top: CGFloat, maxWidth: CGFloat) -> CGFloat {
            let font = NSFont.monospacedDigitSystemFont(ofSize: 10.5, weight: .semibold)
            let measured = ceil((title as NSString).size(withAttributes: [.font: font]).width)
            // Account for NSTextField's ~4pt internal horizontal cell inset plus dot & pill padding.
            let pw = min(maxWidth, 14 + measured + 14)
            let ph: CGFloat = 18
            let box = FlippedView(frame: NSRect(x: (rightEdge - pw) * z, y: top * z, width: pw * z, height: ph * z))
            box.wantsLayer = true
            box.layer?.backgroundColor = bgColor.cgColor
            box.layer?.cornerRadius = (ph / 2) * z
            box.setAccessibilityElement(false)
            addSubview(box)
            strip(7, (ph - 5) / 2, 5, 5, dotColor, radius: 2.5, in: box)
            text(title, 14, 1.5, pw - 16, 10.5, .semibold, textColor, digits: true, in: box)
            return pw
        }
        func grid(_ metrics: [BreakdownMetric], colors: [NSColor] = []) {
            guard !metrics.isEmpty else { return }
            let column = inner / CGFloat(metrics.count)
            for (i, metric) in metrics.enumerated() {
                let x = inset + CGFloat(i) * column
                text(metric.label, x, y, column - 3, 10.5, .medium, quiet, caption: true)
                text(metric.value, x, y + 14, column - 3, 12.5, .semibold, i < colors.count ? colors[i] : ink,
                     digits: true, label: metric.label)
            }
            y += 32
        }

        // Pinned dismiss header (shown only when locked open via click)
        if next.pinned {
            let closeW: CGFloat = 20
            let closeH: CGFloat = 18
            text("Pinned · Click outside to close", inset, y + 1, inner - closeW - 8, 10.5, .semibold,
                 cyan.withAlphaComponent(0.88), caption: true)
            let btn = DismissPinButton(frame: NSRect(x: (inset + inner - closeW) * z, y: y * z,
                                                     width: closeW * z, height: closeH * z))
            btn.onClick = { [weak self] in self?.onDismiss?() }
            addSubview(btn)
            text("×", 0, -0.5, closeW, 13.5, .bold, ink, center: true, caption: true, in: btn)
            y += closeH + 5
            strip(inset, y, inner, 1, NSColor(white: 1, alpha: 0.12))
            y += 8
        }

        // ==================== SIMPLIFIED 2A TOKEN POPUP ====================
        if let tok = next.tokenSummary {
            let headerLeft = tok.model.map { "Context · \($0)" } ?? "Context window"
            var badgeW: CGFloat = 0
            if let tone = tok.tone, let badge = tok.badge {
                badgeW = pill(badge, dotColor: tone.color, textColor: tone.color,
                              bgColor: tone.color.withAlphaComponent(0.16),
                              rightEdge: inset + inner, top: y - 1, maxWidth: inner * 0.45)
            }
            text(headerLeft, inset, y + 1, inner - (badgeW > 0 ? badgeW + 8 : 0), 11.5, .medium, quiet, label: "Latest model")
            y += 22

            // Crisp white token total + muted max window + right-aligned %
            let totalStr = tok.tokens?.formatted() ?? "—"
            let totalFont = NSFont.monospacedDigitSystemFont(ofSize: 21, weight: .bold)
            let totalW = min(inner * 0.56, ceil((totalStr as NSString).size(withAttributes: [.font: totalFont]).width) + 8)
            text(totalStr, inset, y, totalW, 21, .bold, ink, digits: true, label: "Latest request input tokens")

            if let win = tok.contextWindow, win > 0 {
                let maxStr = "/ " + win.formatted()
                let pctStr = tok.tokens.map { "\(Int((min(1.0, Double($0) / Double(win)) * 100).rounded()))%" } ?? "—"
                text(maxStr, inset + totalW + 3, y + 7, inner - totalW - 44, 11.5, .medium, dim, digits: true)
                text(pctStr, inset + inner - 42, y + 6, 42, 12.5, .semibold, ink, right: true, digits: true, label: "Context window")
            } else {
                text("Limit unavailable", inset + totalW + 4, y + 7, inner - totalW - 4, 11, .medium, dim, right: true)
            }
            y += 29

            // Segmented context bar (emerald cached, cyan fresh, dark headroom) + tier tick
            let barH: CGFloat = 7
            let barBox = FlippedView(frame: NSRect(x: inset * z, y: y * z, width: inner * z, height: barH * z))
            barBox.wantsLayer = true
            barBox.layer?.backgroundColor = NSColor(white: 1, alpha: 0.11).cgColor
            barBox.layer?.cornerRadius = (barH / 2) * z
            barBox.layer?.masksToBounds = true
            barBox.setAccessibilityElement(false)
            addSubview(barBox)

            if let total = tok.tokens, total > 0 {
                let denom: Double
                if let win = tok.contextWindow, win > 0 {
                    denom = Double(win)
                } else {
                    denom = Double(max(total, 1))
                }
                let fillFrac = min(1.0, Double(total) / denom)
                if let cached = tok.cachedInput, let fresh = tok.freshInput, cached + fresh > 0 {
                    let cachedFrac = min(fillFrac, Double(cached) / denom)
                    let freshFrac = min(max(0, fillFrac - cachedFrac), Double(fresh) / denom)
                    let cw = inner * CGFloat(cachedFrac)
                    let fw = inner * CGFloat(freshFrac)
                    if cw > 0.5 { strip(0, 0, cw, barH, emerald, in: barBox) }
                    if fw > 0.5 { strip(cw, 0, fw, barH, cyan, in: barBox) }
                } else {
                    let fillColor = tok.tone?.color ?? cyan
                    strip(0, 0, inner * CGFloat(fillFrac), barH, fillColor, in: barBox)
                }
                if let win = tok.contextWindow, win > 0, let thresh = tok.tierThreshold, thresh > 0 && thresh < win {
                    let tx = inner * CGFloat(Double(thresh) / Double(win))
                    strip(max(1, min(inner - 2, tx)), 0, 1.5, barH, amber.withAlphaComponent(0.90), in: barBox)
                }
            }
            y += barH + 10

            // Compact 3-column split strip (Cached / Fresh / Headroom)
            let stripH: CGFloat = 38
            let card = FlippedView(frame: NSRect(x: inset * z, y: y * z, width: inner * z, height: stripH * z))
            card.wantsLayer = true
            card.layer?.backgroundColor = NSColor(white: 1, alpha: 0.05).cgColor
            card.layer?.cornerRadius = 6 * z
            addSubview(card)

            let padX: CGFloat = 9
            let colW = (inner - padX * 2) / 3
            let cachedVal: String
            if let c = tok.cachedInput, let total = tok.tokens, total > 0 {
                let pct = Int((Double(c) * 100.0 / Double(total)).rounded())
                cachedVal = "\(formattedCompactTokens(c)) · \(pct)%"
            } else if let c = tok.cachedInput {
                cachedVal = formattedCompactTokens(c)
            } else {
                cachedVal = "—"
            }
            let freshVal = tok.freshInput.map { formattedCompactTokens($0) } ?? "—"
            let headroomLabel: String
            let headroomVal: String
            if let win = tok.contextWindow, win > 0, let total = tok.tokens {
                headroomLabel = "Headroom"
                headroomVal = formattedCompactTokens(max(0, win - total))
            } else {
                headroomLabel = "Window"
                headroomVal = "—"
            }

            // Col 0: Cached
            strip(padX, 9.5, 5, 5, emerald, radius: 2.5, in: card)
            text("Cached", padX + 8, 5, colW - 10, 10, .medium, quiet, caption: true, in: card)
            text(cachedVal, padX, 19, colW - 4, 12, .semibold, ink, digits: true, label: "Cached input", in: card)
            // Col 1: Fresh
            let x1 = padX + colW
            strip(x1, 9.5, 5, 5, cyan, radius: 2.5, in: card)
            text("Fresh", x1 + 8, 5, colW - 10, 10, .medium, quiet, caption: true, in: card)
            text(freshVal, x1, 19, colW - 4, 12, .semibold, ink, digits: true, label: "Fresh input", in: card)
            // Col 2: Headroom
            let x2 = padX + colW * 2
            text(headroomLabel, x2, 5, colW, 10, .medium, quiet, caption: true, in: card)
            text(headroomVal, x2, 19, colW, 12, .semibold, ink, digits: true, label: headroomLabel, in: card)
            y += stripH + 8

            // Compact 1-line tier info (when model has a long-context tier)
            if let thresh = tok.tierThreshold, thresh > 0 {
                let threshLabel = "\(thresh / 1000)k"
                let multSuffix: String
                if let m = tok.tierMultiplier, m > 1.01 {
                    let formattedMult = abs(m - m.rounded()) < 0.05 ? "\(Int(m.rounded()))×" : String(format: "%.1f×", m)
                    multSuffix = " (\(formattedMult) input)"
                } else {
                    multSuffix = ""
                }
                let over: Bool
                let tierValue: String
                if let measuredTokens = tok.tokens {
                    over = measuredTokens > thresh
                    tierValue = over ? "Above \(threshLabel) tier\(multSuffix)" : "Standard · \(threshLabel) tier"
                } else {
                    over = false
                    tierValue = "\(threshLabel) tier\(multSuffix)"
                }
                text("Pricing tier", inset, y, inner * 0.38, 11, .medium, quiet, caption: true)
                text(tierValue, inset + inner * 0.36, y, inner * 0.64, 11, over ? .semibold : .medium,
                     over ? amber : quiet, right: true, digits: true, label: "Pricing tier")
                y += 18
            }

            frame = NSRect(x: 0, y: 0, width: width, height: ceil((y + 6) * z))
            return frame.height
        }

        // ==================== 1A COST POPUP ====================
        let totalColor = next.burnHot ? orange : .systemYellow
        text(next.title, inset, y, inner * 0.48, 11.5, .medium, quiet)
        let rightMeta: String?
        switch (next.calls, next.model) {
        case let (c?, m?): rightMeta = "\(c) · \(m)"
        case let (c?, nil): rightMeta = c
        case let (nil, m?): rightMeta = m
        default: rightMeta = nil
        }
        if let rightMeta {
            text(rightMeta, inset + inner * 0.44, y, inner * 0.56, 11, .medium, quiet, right: true, label: "Session info")
        }
        y += 17

        let measured = (next.total as NSString).size(withAttributes: [.font: NSFont.monospacedDigitSystemFont(ofSize: 22, weight: .bold)]).width
        let left = min(inner * 0.46, ceil(measured) + 8)
        text(next.total, inset, y, left, 22, .bold, totalColor, digits: true, label: next.title)
        let latestVal = next.rates.first { $0.label == "Latest" }?.value
        if let life = next.lifetime {
            let rightLine = latestVal.map { "Last \($0) · Life \(life)" } ?? "Lifetime \(life)"
            text(rightLine, inset + left, y + 8, inner - left, 11, .semibold, quiet,
                 right: true, digits: true, label: "Latest and lifetime")
        }
        y += 30

        // Compact 3-stat strip: 5 min / 1 hour / Avg · Peak (with unit)
        if !next.windows.isEmpty {
            let stripH: CGFloat = 38
            let card = FlippedView(frame: NSRect(x: inset * z, y: y * z, width: inner * z, height: stripH * z))
            card.wantsLayer = true
            card.layer?.backgroundColor = NSColor(white: 1, alpha: 0.05).cgColor
            card.layer?.cornerRadius = 6 * z
            addSubview(card)

            let padX: CGFloat = 9
            let usable = inner - padX * 2
            let w5 = next.windows.first { $0.label == "Last 5 min" }?.value
            let w1h = next.windows.first { $0.label == "Last hour" }?.value
            let avgVal = next.rates.first { $0.label == "Average" }?.value
            let peakVal = next.rates.first { $0.label == "Peak" }?.value
            let unitSuffix = next.unit == "Cost per turn" ? "/turn" : "/req"

            let items: [(String, String, NSColor, CGFloat)]
            if let w5, let w1h {
                let thirdLabel = (avgVal != nil && peakVal != nil) ? "Avg · Peak \(unitSuffix)" : "Lifetime"
                let thirdVal = (avgVal != nil && peakVal != nil) ? "\(avgVal!) · \(peakVal!)" : (next.lifetime ?? "—")
                items = [
                    ("5 min", w5, next.burnHot ? orange : ink, usable * 0.27),
                    ("1 hour", w1h, ink, usable * 0.27),
                    (thirdLabel, thirdVal, ink, usable * 0.46),
                ]
            } else {
                let colW = usable / CGFloat(max(1, min(3, next.windows.count)))
                items = next.windows.prefix(3).map { ($0.label, $0.value, ink, colW) }
            }
            var cx = padX
            for item in items {
                text(item.0, cx, 5, item.3 - 2, 10, .medium, dim, caption: true, in: card)
                text(item.1, cx, 19, item.3, 12, .semibold, item.2, digits: true, label: item.0, in: card)
                cx += item.3
            }
            y += stripH + 4
        }

        // Spend mix + Alt 1 inline cache pill + Est. cache-miss overhead
        if let split = next.costSplit, split.total > 0 {
            divider()
            let uncachedDominant = (split.uncached / split.total) >= 0.35
            var cachePillW: CGFloat = 0
            if let pct = next.cacheHitPercent {
                if next.cacheWarning {
                    let pillText = uncachedDominant && inner >= 290 ? "\(pct)% cache · cold input" : "\(pct)% cache"
                    cachePillW = pill(pillText, dotColor: orange, textColor: softAmber,
                                      bgColor: orange.withAlphaComponent(0.16),
                                      rightEdge: inset + inner, top: y - 1, maxWidth: inner - 74)
                } else {
                    cachePillW = pill("\(pct)% cache", dotColor: emerald, textColor: emerald,
                                      bgColor: emerald.withAlphaComponent(0.14),
                                      rightEdge: inset + inner, top: y - 1, maxWidth: inner - 74)
                }
            }
            text("Spend mix", inset, y + 1, inner - (cachePillW > 0 ? cachePillW + 8 : 0), 12, .semibold, ink)
            y += 22

            // 4-segment bar
            let barContainer = FlippedView(frame: NSRect(x: inset * z, y: y * z, width: inner * z, height: 5 * z))
            barContainer.wantsLayer = true
            barContainer.layer?.backgroundColor = NSColor(white: 1, alpha: 0.12).cgColor
            barContainer.layer?.cornerRadius = 2.5 * z
            barContainer.layer?.masksToBounds = true
            barContainer.setAccessibilityElement(false)
            addSubview(barContainer)
            var sx: CGFloat = 0
            for (val, col) in [(split.uncached, cyan), (split.cached, emerald), (split.output, purple), (split.subagents, amber)] {
                let sw = inner * CGFloat(val / split.total)
                if sw > 0.3 {
                    strip(sx, 0, sw, 5, col, in: barContainer)
                    sx += sw
                }
            }
            y += 11

            // 2x2 legend with $ and %
            let colW = (inner - 10) / 2
            let uncachedValueColor = (next.cacheWarning && uncachedDominant) ? softAmber : ink
            let items: [(String, Double, NSColor, NSColor)] = [
                ("Uncached", split.uncached, cyan, uncachedValueColor),
                ("Cached", split.cached, emerald, ink),
                ("Output", split.output, purple, ink),
                ("Subagents", split.subagents, amber, ink),
            ]
            for rowIdx in 0..<2 {
                for colIdx in 0..<2 {
                    let (lbl, amt, dotCol, valCol) = items[rowIdx * 2 + colIdx]
                    let x = inset + CGFloat(colIdx) * (colW + 10)
                    let pct = Int((amt * 100.0 / split.total).rounded())
                    let valStr = amt > 0 ? "\(formattedCost(amt, pending: false)) \(pct)%" : "$0.00"
                    strip(x, y + 5.5, 5, 5, dotCol, radius: 2.5)
                    text(lbl, x + 9, y, colW * 0.48, 11, .medium, quiet, caption: true)
                    text(valStr, x + colW * 0.44, y, colW * 0.56, 11, .semibold, valCol,
                         right: true, digits: true, label: lbl)
                }
                y += 18
            }

            // Alt 1 + Est. cache-miss overhead (clean single row, no orange box)
            if next.cacheWarning, let overhead = next.cacheMissOverhead, overhead >= 0.01 {
                y += 2
                text("Est. cache-miss overhead", inset, y, inner * 0.62, 11, .medium, quiet, caption: true)
                text("+\(formattedCost(overhead, pending: false)) today", inset + inner * 0.58, y, inner * 0.42,
                     11, .semibold, softAmber, right: true, digits: true, label: "Estimated cache miss overhead")
                y += 17
            }
        } else if !next.tokens.isEmpty || !next.cache.isEmpty {
            divider()
            text("Tokens", inset, y, inner * 0.55, 12, .semibold, ink)
            if let share = next.inputShare {
                text(share.formatted(.percent.precision(.fractionLength(0))) + " of I/O is input", inset + inner * 0.4, y,
                     inner * 0.6, 11, .medium, quiet, right: true)
                strip(inset, y + 20, inner, 4, purple, radius: 2)
                strip(inset, y + 20, inner * share, 4, cyan, radius: 2)
                y += 29
            } else { y += 20 }
            grid(next.tokens, colors: [cyan, purple])
            grid(next.cache)
        }

        // Last hour activity (12 × 5m clock-time stacked bars) + Top cost drivers
        if !next.buckets.isEmpty || !next.drivers.isEmpty {
            divider()
            if !next.buckets.isEmpty {
                text("Last hour activity", inset, y, inner * 0.54, 12, .semibold, ink)
                let defaultReadout = "12 × 5m buckets"
                let readout = text(defaultReadout, inset + inner * 0.48, y + 0.5, inner * 0.52,
                                   10.5, .medium, quiet, right: true, digits: true)
                y += 19

                let chartH: CGFloat = 34
                let chartBox = FlippedView(frame: NSRect(x: inset * z, y: y * z, width: inner * z, height: chartH * z))
                chartBox.wantsLayer = true
                chartBox.layer?.backgroundColor = NSColor(white: 1, alpha: 0.045).cgColor
                chartBox.layer?.cornerRadius = 5 * z
                addSubview(chartBox)

                let maxBucket = max(next.buckets.map(\.total).max() ?? 0.01, 0.0001)
                let pad: CGFloat = 4
                let gap: CGFloat = 3
                let n = CGFloat(next.buckets.count)
                let barW = max(3, (inner - pad * 2 - gap * (n - 1)) / n)
                let usableH = chartH - 8

                for (idx, bucket) in next.buckets.enumerated() {
                    let bx = pad + CGFloat(idx) * (barW + gap)
                    let colView = BucketColumnView(frame: NSRect(x: bx * z, y: 2 * z, width: barW * z, height: (chartH - 4) * z))
                    colView.wantsLayer = true
                    colView.layer?.cornerRadius = 2 * z
                    let startLabel = formattedClockTime(bucket.start) ?? ""
                    let endLabel = formattedClockTime(bucket.start + 300) ?? ""
                    let rangeText = (!startLabel.isEmpty && !endLabel.isEmpty) ? "\(startLabel)–\(endLabel)" : "5m"
                    let hoverText = bucket.total > 0
                        ? "\(rangeText) · \(formattedCost(bucket.total, pending: false))"
                        : "\(rangeText) · idle"
                    colView.toolTip = hoverText
                    colView.onHover = { [weak readout] active in
                        readout?.stringValue = active ? hoverText : defaultReadout
                    }
                    chartBox.addSubview(colView)

                    if bucket.total <= 0 {
                        strip(0, usableH + 2, barW, 2, NSColor(white: 1, alpha: 0.10), radius: 1, in: colView)
                    } else {
                        let totalH = max(4, CGFloat(bucket.total / maxBucket) * usableH)
                        var bottomY = usableH + 4
                        let segs: [(Double, NSColor)] = [
                            (bucket.uncached, cyan),
                            (bucket.cached, emerald),
                            (bucket.output, purple),
                            (bucket.subagents, amber),
                        ]
                        for (val, col) in segs where val > 0 {
                            let sh = max(1.5, totalH * CGFloat(val / bucket.total))
                            let topY = max(2, bottomY - sh)
                            strip(0, topY, barW, bottomY - topY, col, radius: 1, in: colView)
                            bottomY = topY
                        }
                    }
                }
                y += chartH + 3
                text("-60m", inset + 2, y, 42, 9.5, .medium, dim, caption: true)
                text("-30m", inset + inner / 2 - 20, y, 40, 9.5, .medium, dim, center: true, caption: true)
                text("now", inset + inner - 36, y, 34, 9.5, .medium, dim, right: true, caption: true)
                y += 16
            }

            if !next.drivers.isEmpty {
                if !next.buckets.isEmpty { y += 2 }
                text("Top cost drivers", inset, y, inner, 11, .semibold, quiet, caption: true)
                y += 17
                let costFont = NSFont.monospacedDigitSystemFont(ofSize: 11.5, weight: .semibold)
                for driver in next.drivers {
                    let dotColor: NSColor
                    switch driver.kind {
                    case "uncached": dotColor = cyan
                    case "cached": dotColor = emerald
                    case "output": dotColor = purple
                    case "subagent": dotColor = amber
                    default: dotColor = cyan
                    }
                    let costStr = formattedCost(driver.cost, pending: false)
                    let costW = ceil((costStr as NSString).size(withAttributes: [.font: costFont]).width) + 8
                    strip(inset, y + 5.5, 5, 5, dotColor, radius: 2.5)
                    var xCursor = inset + 9
                    if let clock = formattedClockTime(driver.ts) {
                        text(clock, xCursor, y, 42, 10.5, .medium, dim, digits: true, caption: true)
                        xCursor += 44
                    }
                    let labelW = max(40, (inset + inner - costW - 6) - xCursor)
                    text(driver.label, xCursor, y, labelW, 11, .medium, ink.withAlphaComponent(0.92), caption: true)
                    text(costStr, inset + inner - costW, y, costW, 11.5, .semibold, ink,
                         right: true, digits: true, label: driver.label)
                    y += 18
                }
            }
        } else if let unit = next.unit, !next.rates.isEmpty {
            divider()
            text(unit, inset, y, inner * 0.65, 12, .semibold, ink)
            text("Lifetime", inset + inner * 0.7, y, inner * 0.3, 11, .medium, quiet, right: true)
            y += 19
            grid(next.rates)
        }

        // Helpers: clickable individual subagents + omitted aggregate + auto-review summary
        if !next.subagents.isEmpty || next.reviewSummary != nil {
            divider()
            let heading = next.extraSubagents != nil ? "Subagents (top 5)" : "Subagents"
            text(heading, inset, y, inner * 0.55, 12, .semibold, ink)
            let subHint = next.subagents.contains(where: \.clickable) ? "Click to open" : "Lifetime"
            text(subHint, inset + inner * 0.45, y, inner * 0.55, 10.5, .medium, dim, right: true)
            y += 20
            let detailFont = NSFont.monospacedDigitSystemFont(ofSize: 11.5, weight: .semibold)
            for sub in next.subagents {
                let rowView = ClickableSubagentRow(frame: NSRect(x: (inset - 4) * z, y: (y - 2) * z,
                                                                 width: (inner + 8) * z, height: 22 * z),
                                                   clickable: sub.clickable,
                                                   accessibilityTitle: "Open subagent \(sub.role), \(sub.detail)")
                rowView.onClick = { [weak self] in self?.onSelectSubagent?(sub.id) }
                rowView.toolTip = sub.clickable ? "Open subagent thread (\(sub.role))" : sub.role
                addSubview(rowView)
                strip(4, 8.5, 5, 5, purple, radius: 2.5, in: rowView)
                let titleStr = sub.model.map { "\(sub.role) · \($0)" } ?? sub.role
                let chevronW: CGFloat = sub.clickable ? 11 : 0
                let measuredDetail = ceil((sub.detail as NSString).size(withAttributes: [.font: detailFont]).width) + 10
                let detailW = min(inner * 0.50, max(56, measuredDetail))
                let rightLimit = 4 + inner
                let detailX = rightLimit - chevronW - detailW
                let titleW = max(40, detailX - 13 - 6)
                text(titleStr, 13, 2.5, titleW, 11.5, .medium, ink, caption: sub.clickable, in: rowView)
                text(sub.detail, detailX, 2.5, detailW, 11.5, .semibold, ink,
                     right: true, digits: true, label: sub.clickable ? nil : sub.role, caption: sub.clickable, in: rowView)
                if sub.clickable {
                    text("›", rightLimit - 9, 1.5, 9, 13, .semibold, cyan.withAlphaComponent(0.85),
                         right: true, caption: true, in: rowView)
                }
                y += 22
            }
            if let extra = next.extraSubagents {
                text(extra.label, inset, y, inner * 0.52, 11.5, .medium, quiet)
                text(extra.value, inset + inner * 0.52, y, inner * 0.48, 11.5, .semibold, ink,
                     right: true, digits: true, label: extra.label)
                y += 19
            }
            if let rev = next.reviewSummary {
                text(rev.label, inset, y, inner * 0.45, 11.5, .medium, quiet)
                text(rev.value, inset + inner * 0.45, y, inner * 0.55, 11.5, .semibold, ink,
                     right: true, digits: true, label: rev.label)
                y += 19
            }
        }
        frame = NSRect(x: 0, y: 0, width: width, height: ceil((y + 7) * z))
        return frame.height
    }
}
