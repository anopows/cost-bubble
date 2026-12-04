import AppKit
import ApplicationServices

final class SignalBars: NSView {
    var agentCount = 0 { didSet { if oldValue != agentCount { needsDisplay = true } } }
    var contextFraction: Double? { didSet { if oldValue != contextFraction { needsDisplay = true } } }
    override func draw(_ dirtyRect: NSRect) {
        let unit = bounds.width / 17
        for index in 0..<4 {
            let height = CGFloat(4 + index * 3) * unit
            NSColor.white.withAlphaComponent(0.18).setFill()
            let rect = NSRect(x: CGFloat(index) * 4.5 * unit, y: agentCount > 0 ? 4 * unit : unit, width: 2.8 * unit, height: agentCount > 0 ? height * 0.78 : height)
            let shape = NSBezierPath(roundedRect: rect, xRadius: unit, yRadius: unit)
            shape.fill()
            let portion = min(1, max(0, (contextFraction ?? 0) * 4 - Double(index)))
            if portion > 0 {
                NSGraphicsContext.saveGraphicsState()
                NSBezierPath(rect: NSRect(x: rect.minX, y: rect.minY, width: rect.width,
                                          height: rect.height * CGFloat(portion))).addClip()
                NSColor.systemCyan.setFill()
                shape.fill()
                NSGraphicsContext.restoreGraphicsState()
            }
        }
        NSColor.systemPurple.setFill()
        for index in 0..<min(4, agentCount) {
            NSBezierPath(ovalIn: CGRect(x: CGFloat(index)*4.5*unit, y: 0, width: 2.8*unit, height: 2.8*unit)).fill()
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
    let price = NSTextField(labelWithString: "")
    let bars = SignalBars()
    let tokenLabel = NSTextField(labelWithString: "")
    let arrow = NSTextField(labelWithString: "▸")
    let label = SessionTitle(labelWithString: "")
    var zoom: CGFloat = 1
    override init(frame: NSRect) {
        super.init(frame: frame)
        for view in [price, bars, tokenLabel, arrow, label] { addSubview(view) }
        tokenLabel.textColor = .systemCyan
        tokenLabel.isHidden = true
        label.lineBreakMode = .byTruncatingTail
        label.cell?.usesSingleLineMode = true
        label.maximumNumberOfLines = 1
        label.setAccessibilityRole(.button)
        arrow.textColor = .systemCyan
    }
    required init?(coder: NSCoder) { nil }

    func show(_ row: DisplayRow, zoom: CGFloat) {
        self.zoom = zoom
        price.stringValue = row.amount
        price.font = .monospacedDigitSystemFont(ofSize: 15 * zoom, weight: .bold)
        price.textColor = row.current ? .systemYellow : NSColor.white.withAlphaComponent(0.76)
        price.toolTip = row.tooltip
        label.stringValue = row.title.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        label.font = .systemFont(ofSize: 12.5 * zoom, weight: row.current ? .bold : .semibold)
        label.textColor = row.current ? .white : NSColor.white.withAlphaComponent(0.73)
        label.toolTip = row.title
        bars.agentCount = row.agentCount
        bars.contextFraction = row.contextFraction
        bars.setAccessibilityLabel(row.agentCount == 0 ? "Session tokens" : "Session tokens, \(row.agentCount) subagents")
        bars.setAccessibilityValue(row.contextFraction?.formatted(.percent) ?? "Context window unavailable")
        bars.setAccessibilityElement(true)
        tokenLabel.font = .monospacedDigitSystemFont(ofSize: 12*zoom, weight: .semibold)
        arrow.isHidden = !row.current
        arrow.font = .systemFont(ofSize: 9 * zoom, weight: .bold)
        needsLayout = true
    }
    override func layout() {
        super.layout()
        func fit(_ field: NSTextField, at x: CGFloat, width: CGFloat? = nil) -> CGFloat {
            let size = field.intrinsicContentSize
            let height = min(bounds.height, size.height)
            field.frame = CGRect(x: x, y: ((bounds.height-height)/2).rounded(),
                                 width: width ?? ceil(size.width), height: height)
            return field.frame.maxX
        }
        var x = fit(price, at: 0) + 9 * zoom
        bars.frame = CGRect(x: x, y: (bounds.height - 15 * zoom)/2, width: 17 * zoom, height: 15 * zoom)
        x = bars.frame.maxX + 7 * zoom
        if !tokenLabel.isHidden { x = fit(tokenLabel, at: x, width: min(tokenLabel.intrinsicContentSize.width, bounds.width*0.46)) + 4*zoom }
        if !arrow.isHidden { x = fit(arrow, at: x) }
        _ = fit(label, at: x, width: max(0, bounds.width-x))
    }
}
