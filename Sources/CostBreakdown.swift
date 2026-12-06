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
    var windowDescription: String?
    var tokenTone: TokenTone?
    var tokenBadge: String?
    var calls: String?
    var burnHot: Bool = false
    var windows: [BreakdownMetric] = []
    var costSplit: CostSplit?
    var cacheHitPercent: Int?
    var cacheWarning: Bool = false
    var tokens: [BreakdownMetric] = []
    var inputShare: Double?
    var cache: [BreakdownMetric] = []
    var unit: String?
    var turns: [Double] = []
    var rates: [BreakdownMetric] = []
    var subagents: [SubagentRow] = []
    var extraSubagents: BreakdownMetric?
    var reviewSummary: BreakdownMetric?
    var helpers: [BreakdownMetric] = []

    static func estimate(amount: String, lifetime: String, stats: Usage?, model: String?,
                         spend: SpendDetail?, helpers: [SessionHelper], contextTokens: Int?,
                         subagentsClickable: Bool, now: Double) -> Self {
        var content = Self(title: "Today’s estimate", total: amount, model: model)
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
        let (subRows, overflow) = SessionPresentation.subagentRows(helpers, clickable: subagentsClickable)
        content.subagents = subRows
        content.extraSubagents = overflow
        content.reviewSummary = SessionPresentation.reviewRow(helpers)
        content.helpers = SessionPresentation.helperRows(helpers)
        return content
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

// Rebuild the text fields only when their content, available width or zoom changes.
// Native labels preserve the exact values for accessibility.
final class BreakdownView: NSView {
    override var isFlipped: Bool { true }
    var onSelectSubagent: ((String) -> Void)?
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
        let quiet = NSColor(white: 0.72, alpha: 1)
        let ink = NSColor(white: 0.96, alpha: 1)
        let cyan = NSColor(srgbRed: 0.22, green: 0.74, blue: 0.97, alpha: 1)
        let emerald = NSColor(srgbRed: 0.20, green: 0.83, blue: 0.60, alpha: 1)
        let purple = NSColor(srgbRed: 0.75, green: 0.56, blue: 1.0, alpha: 1)
        let amber = NSColor(srgbRed: 0.98, green: 0.75, blue: 0.14, alpha: 1)
        let orange = NSColor(srgbRed: 0.98, green: 0.57, blue: 0.24, alpha: 1)
        var y: CGFloat = 10

        func text(_ value: String, _ x: CGFloat, _ top: CGFloat, _ length: CGFloat, _ size: CGFloat,
                  _ weight: NSFont.Weight, _ color: NSColor, right: Bool = false, digits: Bool = false,
                  label: String? = nil, caption: Bool = false, in parent: NSView? = nil) {
            let field = NSTextField(labelWithString: value)
            field.font = digits ? .monospacedDigitSystemFont(ofSize: size * z, weight: weight)
                                : .systemFont(ofSize: size * z, weight: weight)
            field.textColor = color
            field.alignment = right ? .right : .left
            field.lineBreakMode = .byTruncatingTail
            field.maximumNumberOfLines = 1
            field.frame = NSRect(x: x * z, y: top * z, width: length * z, height: ceil((size + 5) * z))
            if caption { field.setAccessibilityElement(false) }
            if let label { field.setAccessibilityLabel(label + ", " + value) }
            (parent ?? self).addSubview(field)
        }
        func strip(_ x: CGFloat, _ top: CGFloat, _ length: CGFloat, _ height: CGFloat, _ color: NSColor,
                   radius: CGFloat = 0, in parent: NSView? = nil) {
            guard length > 0 else { return }
            let view = NSView(frame: NSRect(x: x * z, y: top * z, width: length * z, height: height * z))
            view.wantsLayer = true
            view.layer?.backgroundColor = color.cgColor
            if radius > 0 { view.layer?.cornerRadius = radius * z }
            view.setAccessibilityElement(false)
            (parent ?? self).addSubview(view)
        }
        func divider() {
            y += 6
            strip(inset, y, inner, 1, NSColor(white: 1, alpha: 0.14))
            y += 8
        }
        func grid(_ metrics: [BreakdownMetric], colors: [NSColor] = []) {
            guard !metrics.isEmpty else { return }
            let column = inner / CGFloat(metrics.count)
            for (i, metric) in metrics.enumerated() {
                let x = inset + CGFloat(i) * column
                text(metric.label, x, y, column - 3, 11, .medium, quiet, caption: true)
                text(metric.value, x, y + 15, column - 3, 13, .semibold, i < colors.count ? colors[i] : ink,
                     digits: true, label: metric.label)
            }
            y += 34
        }

        // Top headline
        let totalColor = next.tokenTone?.color ?? (next.burnHot ? orange : .systemYellow)
        let measured = (next.total as NSString).size(withAttributes: [.font: NSFont.monospacedDigitSystemFont(ofSize: 22, weight: .bold)]).width
        let left = next.windows.isEmpty || next.model == nil ? inner : min(inner * 0.68, ceil(measured) + 8)
        text(next.title, inset, y, inner * 0.62, 12, .medium, quiet)
        if let tone = next.tokenTone, let badge = next.tokenBadge {
            text(badge, inset + inner * 0.55, y, inner * 0.45, 11.5, .semibold, tone.color, right: true)
        } else if let calls = next.calls {
            text(calls, inset + inner * 0.65, y, inner * 0.35, 12, .semibold, cyan, right: true)
        }
        y += 16
        text(next.total, inset, y, left, 22, .bold, totalColor, digits: true, label: next.title)
        if let model = next.model {
            if next.windows.isEmpty {
                y += 28
                text(model, inset, y, inner, 12, .medium, quiet, label: "Latest model")
                y += 16
            } else {
                text(model, inset + left, y + 8, inner - left, 11.5, .medium, quiet, right: true, label: "Latest model")
                y += 28
            }
        } else { y += 28 }

        if let window = next.windowDescription {
            text(window, inset, y, inner, 12, .medium, next.tokenTone?.color ?? cyan, label: "Context window")
            y += 17
        }
        if !next.windows.isEmpty {
            y += 3
            let winColors: [NSColor] = next.windows.enumerated().map { idx, m in
                (idx == 0 && next.burnHot && m.label == "Last 5 min") ? orange : ink
            }
            grid(next.windows, colors: winColors)
        }

        // 4-Segment Cost & Cache Split (or token fallback when cost split unavailable)
        if let split = next.costSplit, split.total > 0 {
            divider()
            text("Cost & cache split", inset, y, inner * 0.55, 12, .semibold, ink)
            if let pct = next.cacheHitPercent {
                let badge = (next.cacheWarning ? "⚠ " : "") + "\(pct)% cache hit"
                text(badge, inset + inner * 0.45, y, inner * 0.55, 11.5, .semibold,
                     next.cacheWarning ? orange : emerald, right: true, digits: true)
            }
            y += 19
            // 4-segment bar
            let barContainer = NSView(frame: NSRect(x: inset * z, y: y * z, width: inner * z, height: 5 * z))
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
            // 2x2 cost legend
            let colW = (inner - 10) / 2
            let items: [(String, Double, NSColor)] = [
                ("Uncached", split.uncached, cyan),
                ("Cached", split.cached, emerald),
                ("Output", split.output, purple),
                ("Subagents", split.subagents, amber),
            ]
            for rowIdx in 0..<2 {
                for colIdx in 0..<2 {
                    let (lbl, amt, col) = items[rowIdx * 2 + colIdx]
                    let x = inset + CGFloat(colIdx) * (colW + 10)
                    strip(x, y + 5, 5, 5, col, radius: 2.5)
                    text(lbl, x + 9, y, colW * 0.55, 11, .medium, quiet, caption: true)
                    text(formattedCost(amt, pending: false), x + colW * 0.50, y, colW * 0.50, 11.5, .semibold,
                         col, right: true, digits: true, label: lbl)
                }
                y += 18
            }
            if next.cacheWarning, let pct = next.cacheHitPercent {
                y += 2
                let banner = NSView(frame: NSRect(x: inset * z, y: y * z, width: inner * z, height: 22 * z))
                banner.wantsLayer = true
                banner.layer?.backgroundColor = NSColor(srgbRed: 0.98, green: 0.57, blue: 0.24, alpha: 0.16).cgColor
                banner.layer?.borderColor = NSColor(srgbRed: 0.98, green: 0.57, blue: 0.24, alpha: 0.35).cgColor
                banner.layer?.borderWidth = 1
                banner.layer?.cornerRadius = 5 * z
                addSubview(banner)
                let uncachedDominant = split.total > 0 && (split.uncached / split.total) >= 0.35
                let warningText = uncachedDominant
                    ? "Low cache hit (\(pct)%) — uncached input driving spend"
                    : "Low cache hit (\(pct)%) on recent context"
                text(warningText, 7, 4, inner - 14, 10.5, .medium,
                     NSColor(srgbRed: 1, green: 0.82, blue: 0.62, alpha: 1), in: banner)
                y += 26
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

        // Per-request / per-turn rates + sparkline
        if let unit = next.unit {
            divider()
            text(unit, inset, y, inner * 0.65, 12, .semibold, ink)
            if next.turns.count >= 2 {
                text("Last \(next.turns.count) · Lifetime", inset + inner * 0.55, y, inner * 0.45, 11, .medium, quiet, right: true)
            } else {
                text("Lifetime", inset + inner * 0.7, y, inner * 0.3, 11, .medium, quiet, right: true)
            }
            y += 20
            if next.turns.count >= 2 {
                let sparkH: CGFloat = 24
                let sparkBg = NSView(frame: NSRect(x: inset * z, y: y * z, width: inner * z, height: (sparkH + 6) * z))
                sparkBg.wantsLayer = true
                sparkBg.layer?.backgroundColor = NSColor(white: 1, alpha: 0.06).cgColor
                sparkBg.layer?.cornerRadius = 4 * z
                sparkBg.setAccessibilityElement(false)
                addSubview(sparkBg)
                let maxVal = max(next.turns.max() ?? 0.01, 0.0001)
                let avgVal = next.turns.reduce(0, +) / Double(next.turns.count)
                let pad: CGFloat = 4
                let gap: CGFloat = 3
                let n = CGFloat(next.turns.count)
                let barW = max(3, (inner - pad * 2 - gap * (n - 1)) / n)
                for (idx, val) in next.turns.enumerated() {
                    let bh = max(3, CGFloat(val / maxVal) * sparkH)
                    let bx = pad + CGFloat(idx) * (barW + gap)
                    let isLast = idx == next.turns.count - 1
                    let isSpike = avgVal > 0 && val > avgVal * 2.2
                    let barColor: NSColor = isSpike ? orange : (isLast ? .systemYellow : cyan.withAlphaComponent(0.80))
                    strip(bx, (sparkH + 3) - bh, barW, bh, barColor, radius: 1.5, in: sparkBg)
                }
                y += sparkH + 12
            }
            grid(next.rates)
        }

        // Helpers: clickable individual subagents + omitted aggregate + auto-review summary
        if !next.subagents.isEmpty || next.reviewSummary != nil {
            divider()
            let totalSubCount = next.subagents.count + (next.extraSubagents != nil ? 1 : 0)
            let heading = next.extraSubagents != nil ? "Helpers (top 5)" : "Helpers"
            text(heading, inset, y, inner * 0.55, 12, .semibold, ink)
            let subHint = next.subagents.contains(where: \.clickable) ? "Click to open · Lifetime" : "Lifetime"
            text(subHint, inset + inner * 0.45, y, inner * 0.55, 10.5, .medium, quiet, right: true)
            _ = totalSubCount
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
                let measuredDetail = ceil((sub.detail as NSString).size(withAttributes: [.font: detailFont]).width) + 4
                let detailW = min(inner * 0.48, max(54, measuredDetail))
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
