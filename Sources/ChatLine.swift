import AppKit
import ApplicationServices

final class SignalBars: NSView {
    var agentCount = 0 { didSet { if oldValue != agentCount { needsDisplay = true } } }
    var contextFraction: Double? { didSet { if oldValue != contextFraction { needsDisplay = true } } }
    var contextTokens: Int? { didSet { if oldValue != contextTokens { needsDisplay = true } } }

    override func draw(_ dirtyRect: NSRect) {
        let unit = bounds.width / 17
        let fillFraction = SessionPresentation.tokenFill(tokens: contextTokens) ?? contextFraction ?? 0
        let fillColor = SessionPresentation.tokenColor(tokens: contextTokens)
        for index in 0..<4 {
            let height = CGFloat(4 + index * 3) * unit
            NSColor.white.withAlphaComponent(0.20).setFill()
            let rect = NSRect(x: CGFloat(index) * 4.5 * unit, y: agentCount > 0 ? 4 * unit : unit,
                              width: 2.8 * unit, height: agentCount > 0 ? height * 0.78 : height)
            let shape = NSBezierPath(roundedRect: rect, xRadius: unit, yRadius: unit)
            shape.fill()
            let portion = min(1, max(0, fillFraction * 4 - Double(index)))
            if portion > 0 {
                NSGraphicsContext.saveGraphicsState()
                NSBezierPath(rect: NSRect(x: rect.minX, y: rect.minY, width: rect.width,
                                          height: rect.height * CGFloat(portion))).addClip()
                fillColor.setFill()
                shape.fill()
                NSGraphicsContext.restoreGraphicsState()
            }
        }
        NSColor(srgbRed: 0.75, green: 0.52, blue: 0.99, alpha: 1).setFill()
        for index in 0..<min(4, agentCount) {
            NSBezierPath(ovalIn: CGRect(x: CGFloat(index) * 4.5 * unit, y: 0, width: 2.8 * unit, height: 2.8 * unit)).fill()
        }
    }
}

final class SessionTitle: NSTextField {
    var openSession: (() -> Void)?
    override func accessibilityPerformPress() -> Bool {
        guard let openSession else { return false }
        openSession()
        return true
    }
    override func resetCursorRects() {
        super.resetCursorRects()
        addCursorRect(bounds, cursor: .pointingHand)
    }
}

final class ChatLine: NSView {
    let burnDot = NSView()
    let price = NSTextField(labelWithString: "")
    let bars = SignalBars()
    let tokenLabel = NSTextField(labelWithString: "")
    let arrow = NSTextField(labelWithString: "▸")
    let label = SessionTitle(labelWithString: "")
    let cacheBadge = NSTextField(labelWithString: "")
    var zoom: CGFloat = 1

    override init(frame: NSRect) {
        super.init(frame: frame)
        for view in [burnDot, price, bars, tokenLabel, arrow, label, cacheBadge] { addSubview(view) }
        burnDot.wantsLayer = true
        burnDot.layer?.backgroundColor = NSColor(srgbRed: 0.98, green: 0.57, blue: 0.24, alpha: 1).cgColor
        burnDot.isHidden = true
        tokenLabel.isHidden = true
        label.lineBreakMode = .byTruncatingTail
        label.cell?.usesSingleLineMode = true
        label.maximumNumberOfLines = 1
        label.setAccessibilityRole(.button)
        arrow.textColor = NSColor(srgbRed: 0.22, green: 0.74, blue: 0.97, alpha: 1)
        cacheBadge.wantsLayer = true
        cacheBadge.layer?.backgroundColor = NSColor(srgbRed: 0.98, green: 0.57, blue: 0.24, alpha: 0.22).cgColor
        cacheBadge.layer?.cornerRadius = 4
        cacheBadge.textColor = NSColor(srgbRed: 0.99, green: 0.73, blue: 0.45, alpha: 1)
        cacheBadge.alignment = .center
        cacheBadge.isHidden = true
    }
    required init?(coder: NSCoder) { nil }

    func show(_ row: DisplayRow, zoom: CGFloat) {
        self.zoom = zoom
        alphaValue = row.opacity
        burnDot.isHidden = !row.burnHot
        price.stringValue = row.amount
        price.font = .monospacedDigitSystemFont(ofSize: 15 * zoom, weight: .bold)
        let hotColor = NSColor(srgbRed: 0.98, green: 0.57, blue: 0.24, alpha: 1)
        let hotMuted = NSColor(srgbRed: 0.99, green: 0.73, blue: 0.45, alpha: 1)
        price.textColor = row.current ? (row.burnHot ? hotColor : .systemYellow) : (row.burnHot ? hotMuted : NSColor.white.withAlphaComponent(0.88))
        price.toolTip = row.tooltip
        label.stringValue = row.title.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        label.font = .systemFont(ofSize: 12.5 * zoom, weight: row.current ? .bold : .semibold)
        label.textColor = row.current ? .white : NSColor.white.withAlphaComponent(0.86)
        label.toolTip = row.title
        bars.agentCount = row.agentCount
        bars.contextFraction = row.contextFraction
        bars.contextTokens = row.contextTokens
        bars.setAccessibilityLabel(row.agentCount == 0 ? "Session tokens" : "Session tokens, \(row.agentCount) subagents")
        bars.setAccessibilityValue(row.contextTokens.map { "\($0.formatted()) tokens (\(SessionPresentation.tokenBadgeText(tokens: $0)))" } ?? "Token count unavailable")
        bars.setAccessibilityElement(true)
        tokenLabel.font = .monospacedDigitSystemFont(ofSize: 12 * zoom, weight: .semibold)
        tokenLabel.textColor = SessionPresentation.tokenColor(tokens: row.contextTokens)
        arrow.isHidden = !(row.current && row.showArrow)
        arrow.font = .systemFont(ofSize: 9 * zoom, weight: .bold)
        if let pct = row.cacheWarnPercent {
            cacheBadge.stringValue = "cache \(pct)%"
            cacheBadge.font = .monospacedDigitSystemFont(ofSize: 10 * zoom, weight: .semibold)
            cacheBadge.toolTip = "Low cache hit rate (\(pct)%)"
            cacheBadge.isHidden = false
        } else {
            cacheBadge.isHidden = true
        }
        needsLayout = true
    }

    override func layout() {
        super.layout()
        func fit(_ field: NSTextField, at x: CGFloat, width: CGFloat? = nil) -> CGFloat {
            let size = field.intrinsicContentSize
            let height = min(bounds.height, size.height)
            field.frame = CGRect(x: x, y: ((bounds.height - height) / 2).rounded(),
                                 width: width ?? ceil(size.width), height: height)
            return field.frame.maxX
        }
        var x: CGFloat = 0
        if !burnDot.isHidden {
            let d = (5.5 * zoom).rounded()
            burnDot.frame = CGRect(x: 0, y: ((bounds.height - d) / 2).rounded(), width: d, height: d)
            burnDot.layer?.cornerRadius = d / 2
            x = d + 4 * zoom
        }
        x = fit(price, at: x) + 9 * zoom
        bars.frame = CGRect(x: x, y: (bounds.height - 15 * zoom) / 2, width: 17 * zoom, height: 15 * zoom)
        x = bars.frame.maxX + 7 * zoom
        if !tokenLabel.isHidden {
            x = fit(tokenLabel, at: x, width: min(tokenLabel.intrinsicContentSize.width, bounds.width * 0.46)) + 4 * zoom
        }
        if !arrow.isHidden { x = fit(arrow, at: x) + 2 * zoom }
        var rightEdge = bounds.width
        if !cacheBadge.isHidden {
            let bw = ceil(cacheBadge.intrinsicContentSize.width) + 8 * zoom
            let bh = min(bounds.height, ceil(cacheBadge.intrinsicContentSize.height) + 2 * zoom)
            if rightEdge - bw > x + 48 * zoom {
                cacheBadge.frame = CGRect(x: rightEdge - bw, y: ((bounds.height - bh) / 2).rounded(), width: bw, height: bh)
                rightEdge = cacheBadge.frame.minX - 6 * zoom
            } else {
                cacheBadge.frame = .zero
            }
        }
        _ = fit(label, at: x, width: max(0, rightEdge - x))
    }
}
