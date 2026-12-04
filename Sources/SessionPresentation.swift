import AppKit

func preferredWidth() -> CGFloat {
    336
}

func targetX(_ s: Surface, width: CGFloat) -> CGFloat {
    max(s.frame.minX + 6, min(s.sidebarEdge + 6, s.frame.maxX - width - 6)).rounded()
}


struct SessionHelper: Decodable {
    let id: String
    var reviewer: Bool
    var cost: Double?
    var calls: Int?
}

struct SpendDetail: Decodable {
    let average: Double?, peak: Double?, last: Double?
    let unit: String?
    let recent: [[Double]]?
    let helpers: [SessionHelper]?

    func recentCost(seconds: Double, now: Double) -> Double {
        (recent ?? []).reduce(0) { sum, event in
            guard event.count == 2, event[0] > now-seconds, event[0] <= now, event[1] > 0 else { return sum }
            return sum + event[1]
        }
    }
}

enum SessionPresentation {
    static func compact(_ chats: [RecentChat], now: Double, metrics: (String) -> SpendDetail?) -> [RecentChat] {
        chats.compactMap { chat -> (RecentChat, Double)? in
            let spent = metrics(chat.id)?.recentCost(seconds: 300, now: now) ?? 0
            return spent > 0 ? (chat, spent) : nil
        }.sorted { a,b in
            if a.1 != b.1 { return a.1 > b.1 }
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
            }
            byID[item.id] = item
        }
        return byID.values.sorted { $0.id < $1.id }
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
            parts.append(formattedCost(costs.count == group.count ? costs.reduce(0,+) : nil, pending: false))
            return BreakdownMetric(label, parts.joined(separator: " · "))
        }
    }
}
