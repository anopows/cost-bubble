import AppKit

struct BreakdownMetric: Equatable {
    let label: String
    let value: String
    init(_ label: String, _ value: String) { self.label = label; self.value = value }
}

struct CostBreakdown: Equatable {
    let title: String
    let total: String
    let model: String?
    var windowDescription: String?
    var calls: String?
    var windows: [BreakdownMetric] = []
    var tokens: [BreakdownMetric] = []
    var inputShare: Double?
    var cache: [BreakdownMetric] = []
    var unit: String?
    var rates: [BreakdownMetric] = []
    var helpers: [BreakdownMetric] = []

    static func estimate(amount: String, today: Bool, counterpart: String, stats: Usage?,
                         model: String?, spend: SpendDetail?, helpers: [SessionHelper], now: Double) -> Self {
        var content = Self(title: today ? "Today’s estimate" : "Session estimate", total: amount, model: model)
        content.calls = stats?.calls.map { "\($0.formatted()) " + ($0 == 1 ? "call" : "calls") }
        if let spend, spend.recent != nil {
            for (seconds, label) in [(300.0, "Last 5 min"), (3600, "Last hour")] {
                content.windows.append(.init(label, formattedCost(spend.recentCost(seconds: seconds, now: now), pending: false)))
            }
        }
        content.windows.append(.init(today ? "Overall" : "Today", counterpart))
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
            content.rates = [.init("Latest", formattedCost(latest, pending: false)),
                             .init("Average", formattedCost(average, pending: false)),
                             .init("Peak", formattedCost(peak, pending: false))]
        }
        content.helpers = SessionPresentation.helperRows(helpers)
        return content
    }
}

// Rebuild the text fields only when their content, available width or zoom changes.
// Native labels preserve the exact values for accessibility.
final class BreakdownView: NSView {
    override var isFlipped: Bool { true }
    private(set) var content: CostBreakdown?
    private var lastWidth: CGFloat = 0
    private var lastZoom: CGFloat = 0

    func show(_ next: CostBreakdown, width: CGFloat, zoom z: CGFloat) -> CGFloat {
        if content == next && lastWidth == width && lastZoom == z { return frame.height }
        content = next
        lastWidth = width
        lastZoom = z
        subviews.forEach { $0.removeFromSuperview() }
        let w = width/z, inset: CGFloat = 14, inner = w - 2*inset
        let quiet = NSColor(white: 0.75, alpha: 1)
        let ink = NSColor(white: 0.96, alpha: 1)
        let cyan = NSColor.systemCyan, purple = NSColor(srgbRed: 0.75, green: 0.64, blue: 1.0, alpha: 1)
        var y: CGFloat = 10
        func text(_ value: String, _ x: CGFloat, _ top: CGFloat, _ length: CGFloat, _ size: CGFloat,
                  _ weight: NSFont.Weight, _ color: NSColor, right: Bool = false, digits: Bool = false,
                  label: String? = nil, caption: Bool = false) {
            let field = NSTextField(labelWithString: value)
            field.font = digits ? .monospacedDigitSystemFont(ofSize: size*z, weight: weight)
                                : .systemFont(ofSize: size*z, weight: weight)
            field.textColor = color
            field.alignment = right ? .right : .left
            field.lineBreakMode = .byTruncatingTail
            field.maximumNumberOfLines = 1
            field.frame = NSRect(x:x*z, y:top*z, width:length*z, height:ceil((size+5)*z))
            if caption { field.setAccessibilityElement(false) }
            if let label { field.setAccessibilityLabel(label + ", " + value) }
            addSubview(field)
        }
        func strip(_ x: CGFloat, _ top: CGFloat, _ length: CGFloat, _ height: CGFloat, _ color: NSColor) {
            guard length > 0 else { return }
            let view = NSView(frame: NSRect(x:x*z,y:top*z,width:length*z,height:height*z))
            view.wantsLayer = true
            view.layer?.backgroundColor = color.cgColor
            view.setAccessibilityElement(false)
            addSubview(view)
        }
        func divider() {
            y += 6
            strip(inset, y, inner, 1, NSColor(white: 1, alpha: 0.14))
            y += 8
        }
        func grid(_ metrics: [BreakdownMetric], colors: [NSColor] = []) {
            guard !metrics.isEmpty else { return }
            let column = inner/CGFloat(metrics.count)
            for (i, metric) in metrics.enumerated() {
                let x = inset + CGFloat(i)*column
                text(metric.label, x, y, column-3, 11, .medium, quiet, caption: true)
                text(metric.value, x, y+15, column-3, 13, .semibold, i < colors.count ? colors[i] : ink,
                     digits: true, label: metric.label)
            }
            y += 34
        }
        let measured = (next.total as NSString).size(withAttributes: [.font: NSFont.monospacedDigitSystemFont(ofSize: 22, weight: .bold)]).width
        let left = next.windows.isEmpty || next.model == nil ? inner : min(inner*0.68, ceil(measured)+8)
        text(next.title, inset, y, inner*0.65, 12, .medium, quiet)
        if let calls = next.calls { text(calls, inset+inner*0.65, y, inner*0.35, 12, .semibold, cyan, right:true) }
        y += 16
        text(next.total, inset, y, left, 22, .bold, .systemYellow,
             digits: true, label: next.title)
        if let model = next.model {
            if next.windows.isEmpty {
                y += 28
                text(model, inset, y, inner, 12, .medium, quiet, label: "Latest model")
                y += 16
            } else {
                text(model, inset+left, y+8, inner-left, 11.5, .medium, quiet, right:true, label:"Latest model")
                y += 28
            }
        } else { y += 28 }
        if let window = next.windowDescription {
            text(window, inset, y, inner, 12, .medium, cyan, label: "Context window")
            y += 17
        }
        if !next.windows.isEmpty { y += 3; grid(next.windows) }
        if !next.tokens.isEmpty || !next.cache.isEmpty {
            divider()
            text("Tokens", inset, y, inner*0.55, 12, .semibold, ink)
            if let share = next.inputShare {
                text(share.formatted(.percent.precision(.fractionLength(0))) + " of I/O is input", inset+inner*0.4, y,
                     inner*0.6, 11, .medium, quiet, right:true)
                strip(inset, y+20, inner, 4, purple)
                strip(inset, y+20, inner*share, 4, cyan)
                y += 29
            } else { y += 20 }
            grid(next.tokens, colors:[cyan, purple])
            grid(next.cache)
        }
        if let unit = next.unit {
            divider()
            text(unit, inset, y, inner*0.7, 12, .semibold, ink)
            text("Lifetime", inset+inner*0.7, y, inner*0.3, 11, .medium, quiet, right:true)
            y += 20
            grid(next.rates)
        }
        if !next.helpers.isEmpty {
            divider()
            text("Helpers", inset, y, inner*0.7, 12, .semibold, ink)
            text("Lifetime", inset+inner*0.7, y, inner*0.3, 11, .medium, quiet, right:true)
            y += 20
            for metric in next.helpers {
                text(metric.label, inset, y, inner*0.45, 12, .medium, quiet)
                text(metric.value, inset+inner*0.45, y, inner*0.55, 12, .semibold, ink, right:true,
                     digits:true, label:metric.label)
                y += 19
            }
        }
        frame = NSRect(x:0,y:0,width:width,height:ceil((y+7)*z))
        return frame.height
    }
}
