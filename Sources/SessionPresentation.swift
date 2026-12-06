import AppKit

func preferredWidth() -> CGFloat {
    let saved = UserDefaults.standard.double(forKey: "pillWidth")
    return saved >= 240 && saved <= 520 ? CGFloat(saved) : 336
}

func targetX(_ s: Surface, width: CGFloat) -> CGFloat {
    max(s.frame.minX + 6, min(s.sidebarEdge + 6, s.frame.maxX - width - 6)).rounded()
}

struct SessionHelper: Decodable {
    let id: String
    var reviewer: Bool
    var cost: Double?
    var calls: Int?
    var role: String? = nil
    var model: String? = nil
}

struct CostDriver: Decodable, Equatable {
    let ts: Double?
    let cost: Double
    let kind: String
    let label: String
}

struct SpendDetail: Decodable {
    let average: Double?, peak: Double?, last: Double?
    let unit: String?
    let recent: [[Double]]?
    let helpers: [SessionHelper]?
    let turns: [Double]?
    var buckets: [[Double]]? = nil
    var drivers: [CostDriver]? = nil

    func recentCost(seconds: Double, now: Double) -> Double {
        (recent ?? []).reduce(0) { sum, event in
            guard event.count == 2, event[0] > now - seconds, event[0] <= now + 60, event[1] > 0 else { return sum }
            return sum + event[1]
        }
    }

    func decayScore(now: Double, halfLife: Double = 150) -> Double {
        (recent ?? []).reduce(0) { sum, event in
            guard event.count == 2, event[0] <= now + 60, event[1] > 0 else { return sum }
            let age = max(0, now - event[0])
            return sum + event[1] * pow(0.5, age / halfLife)
        }
    }

    func isBurnHot(now: Double) -> Bool {
        decayScore(now: now) >= 1.5 || recentCost(seconds: 300, now: now) >= 1.5
    }
}

enum TokenTone: Equatable {
    case mint, cyan, yellow, orange, red

    var color: NSColor {
        switch self {
        case .mint: return NSColor(srgbRed: 0.20, green: 0.83, blue: 0.60, alpha: 1)
        case .cyan: return NSColor(srgbRed: 0.22, green: 0.74, blue: 0.97, alpha: 1)
        case .yellow: return NSColor(srgbRed: 0.99, green: 0.88, blue: 0.28, alpha: 1)
        case .orange: return NSColor(srgbRed: 0.98, green: 0.57, blue: 0.24, alpha: 1)
        case .red: return NSColor(srgbRed: 0.97, green: 0.44, blue: 0.44, alpha: 1)
        }
    }
}

enum SessionPresentation {
    static let burnCutoff: Double = 0.15

    static func tokenTone(tokens: Int?) -> TokenTone {
        let t = tokens ?? 0
        if t >= 300_000 { return .red }
        if t >= 200_000 { return .orange }
        if t >= 100_000 { return .yellow }
        if t >= 50_000 { return .cyan }
        return .mint
    }

    static func tokenFill(tokens: Int?) -> Double? {
        guard let t = tokens, t >= 0 else { return nil }
        if t == 0 { return 0 }
        if t < 50_000 { return max(0.08, 0.25 * Double(t) / 50_000.0) }
        if t < 100_000 { return 0.25 + 0.25 * Double(t - 50_000) / 50_000.0 }
        if t < 200_000 { return 0.50 + 0.25 * Double(t - 100_000) / 100_000.0 }
        if t < 300_000 { return 0.75 + 0.25 * Double(t - 200_000) / 100_000.0 }
        return 1.0
    }

    static func tokenBadgeText(tokens: Int?) -> String {
        let t = tokens ?? 0
        if t >= 300_000 { return "300k+" }
        if t >= 200_000 { return "200–300k" }
        if t >= 100_000 { return "100–200k" }
        if t >= 50_000 { return "50–100k" }
        return "0–50k"
    }

    static func tokenColor(tokens: Int?) -> NSColor {
        tokenTone(tokens: tokens).color
    }

    static func rowOpacity(current: Bool, expanded: Bool, decayScore: Double, fallbackIdle: Bool = false) -> CGFloat {
        if current { return 1.0 }
        if fallbackIdle && !expanded { return 0.30 }
        if expanded {
            let norm = min(1.0, max(0.0, decayScore / 1.4))
            return CGFloat(0.58 + norm * 0.34)
        }
        let norm = min(1.0, max(0.0, (decayScore - burnCutoff) / 1.1))
        return CGFloat(0.38 + norm * 0.52)
    }

    static func compact(_ chats: [RecentChat], now: Double, metrics: (String) -> SpendDetail?) -> [RecentChat] {
        chats.compactMap { chat -> (RecentChat, Double)? in
            let score = metrics(chat.id)?.decayScore(now: now) ?? 0
            return score >= burnCutoff ? (chat, score) : nil
        }.sorted { a, b in
            if abs(a.1 - b.1) > 1e-6 { return a.1 > b.1 }
            if a.0.updated != b.0.updated { return (a.0.updated ?? 0) > (b.0.updated ?? 0) }
            return a.0.id < b.0.id
        }.prefix(2).map { $0.0 }
    }

    static func helpers(_ metadata: [SessionHelper], _ usage: [SessionHelper]) -> [SessionHelper] {
        var byID = [String: SessionHelper]()
        for var item in metadata + usage {
            if let previous = byID[item.id] {
                item.reviewer = previous.reviewer || item.reviewer
                item.cost = item.cost ?? previous.cost
                item.calls = item.calls ?? previous.calls
                item.role = item.role ?? previous.role
                item.model = item.model ?? previous.model
            }
            byID[item.id] = item
        }
        return byID.values.sorted { $0.id < $1.id }
    }

    static func subagentRows(_ all: [SessionHelper], clickable: Bool) -> ([SubagentRow], BreakdownMetric?) {
        let sorted = all.filter { !$0.reviewer }
            .sorted { a, b in
                let ca = a.cost ?? -1, cb = b.cost ?? -1
                if ca != cb { return ca > cb }
                let ra = a.calls ?? -1, rb = b.calls ?? -1
                if ra != rb { return ra > rb }
                return a.id < b.id
            }
        let rows = sorted.prefix(5).map { helper -> SubagentRow in
            var parts: [String] = []
            if let calls = helper.calls {
                parts.append(calls.formatted() + (calls == 1 ? " call" : " calls"))
            }
            parts.append(formattedCost(helper.cost, pending: false))
            let title = (helper.role?.isEmpty == false ? helper.role! : "subagent")
            return SubagentRow(id: helper.id, role: title, model: helper.model,
                               detail: parts.joined(separator: " · "), clickable: clickable)
        }
        let omitted = Array(sorted.dropFirst(5))
        let overflow: BreakdownMetric?
        if omitted.isEmpty {
            overflow = nil
        } else {
            var parts: [String] = []
            let calls = omitted.compactMap { $0.calls }
            if calls.count == omitted.count {
                let totalCalls = calls.reduce(0, +)
                parts.append(totalCalls.formatted() + (totalCalls == 1 ? " call" : " calls"))
            }
            let costs = omitted.compactMap { $0.cost }
            let amount = costs.isEmpty ? "—" : formattedCost(costs.reduce(0, +), pending: false)
            parts.append(amount)
            overflow = BreakdownMetric("+\(omitted.count) more subagents", parts.joined(separator: " · "))
        }
        return (rows, overflow)
    }

    static func reviewRow(_ all: [SessionHelper]) -> BreakdownMetric? {
        let group = all.filter { $0.reviewer }
        guard !group.isEmpty else { return nil }
        let label = "Auto-review ×" + String(group.count)
        var parts: [String] = []
        let calls = group.compactMap { $0.calls }
        if calls.count == group.count {
            let number = calls.reduce(0, +)
            parts.append(number.formatted() + (number == 1 ? " call" : " calls"))
        }
        let costs = group.compactMap { $0.cost }
        parts.append(formattedCost(costs.count == group.count ? costs.reduce(0, +) : nil, pending: false))
        return BreakdownMetric(label, parts.joined(separator: " · "))
    }

    static func helperRows(_ all: [SessionHelper]) -> [BreakdownMetric] {
        [false, true].compactMap { reviewer in
            let group = all.filter { $0.reviewer == reviewer }
            guard !group.isEmpty else { return nil }
            let label = (reviewer ? "Auto-review" : "Subagents") + " ×" + String(group.count)
            var parts: [String] = []
            let calls = group.compactMap { $0.calls }
            if calls.count == group.count {
                let number = calls.reduce(0, +)
                parts.append(number.formatted() + (number == 1 ? " call" : " calls"))
            }
            let costs = group.compactMap { $0.cost }
            parts.append(formattedCost(costs.count == group.count ? costs.reduce(0, +) : nil, pending: false))
            return BreakdownMetric(label, parts.joined(separator: " · "))
        }
    }
}
