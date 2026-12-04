import Foundation

let clock = 1000.0
func chat(_ id: String) -> RecentChat { RecentChat(id: id, title: id, updated: clock) }
func decode(_ text: String) throws -> SpendDetail {
    try JSONDecoder().decode(SpendDetail.self, from: Data(text.utf8))
}
let samples = [
    "old": try decode(#"{"recent":[[700,35]]}"#),
    "busy": try decode(#"{"recent":[[975,0.15],[995,0.02]]}"#),
    "small": try decode(#"{"recent":[[999,0.01]]}"#),
    "free": try decode(#"{"recent":[[990,0],[1001,100]]}"#),
    "unpriced": try decode("{}")
]
let candidates = ["old", "small", "free", "unpriced", "busy"].map(chat)
precondition(SessionPresentation.compact(candidates, now: clock) { samples[$0] }.map(\.id) == ["busy", "small"])
precondition(SessionPresentation.compact(candidates, now: clock + 301) { samples[$0] }.isEmpty)
let metadata = [SessionHelper(id: "guardian", reviewer: true), SessionHelper(id: "worker", reviewer: false)]
let usage = [SessionHelper(id: "guardian", reviewer: false, cost: 0, calls: 5)]
let combined = SessionPresentation.helpers(metadata, usage)
precondition(combined.filter { !$0.reviewer }.map(\.id) == ["worker"])
precondition(SessionPresentation.helperRows(combined) == [.init("Subagents ×1", "—"), .init("Auto-review ×1", "5 calls · $0.00")])
print("Shared compact rows, expiry, helper dots and cost expansion passed.")

import AppKit

_ = NSApplication.shared
let hud = Controller()
hud.configurePanels()
precondition(hud.dragSurface.layer?.backgroundColor?.alpha == 1)
let multiline = ChatLine(frame: NSRect(x: 0, y: 0, width: 310, height: 20))
let pastedTitle = "Review output\r\n    line two\nline three"
multiline.show(DisplayRow(amount: "$0.19", title: pastedTitle, tooltip: "", current: false,
                          contextFraction: 0.15, agentCount: 0), zoom: 1)
multiline.layoutSubtreeIfNeeded()
precondition(multiline.label.stringValue == "Review output line two line three")
precondition(multiline.label.toolTip == pastedTitle)
precondition(multiline.label.frame.height > 0 && multiline.bounds.contains(multiline.label.frame))
let now = Date().timeIntervalSince1970
for provider in ["codex","antigravity","claude"] {
    let open = RecentChat(id: "open", title: "Plan the release", updated: now)
    let busy = RecentChat(id: "busy", title: "Review desktop packaging", updated: now)
    let idle = RecentChat(id: "idle", title: "Check the changelog", updated: now)
    let detail = try decode("""
        {"recent":[[\(now-20),0.12]],"helpers":[{"id":"a","reviewer":false,"cost":0.2},
        {"id":"r","reviewer":true,"cost":0,"calls":3}]}
        """)
    let stats = Usage(cost: 3.58, ended: now, calls: 8, inputTokens: 1000, outputTokens: 50, cacheReadTokens: 800)
    hud.active = provider + "/example"
    hud.scope = open.id
    hud.currentTitle = open.title
    hud.recentChats = [idle,busy,open]
    hud.reports[provider] = [open.id:stats,busy.id:stats,idle.id:stats]
    hud.dailyReports[provider] = hud.reports[provider]
    hud.activity[provider] = [open.id:detail,busy.id:detail]
    for chat in hud.recentChats {
        let value = chat.id == idle.id ? try decode("{}") : detail
        hud.spending[provider + "/" + chat.id] = (Date(), value)
    }
    hud.nextList = .distantFuture
    hud.lockedDetail = nil
    hud.pinned = false
    hud.suppressHover = true
    hud.pillFrame = CGRect(x: 30,y: 300,width: 336,height: 32)
    hud.panel.setFrame(hud.pillFrame,display: true)
    hud.panel.orderFrontRegardless()
    hud.tokenDetails[provider + "/" + open.id] = (Date(), TokenDetail(context: 40_000, model: "example", contextWindow: 258_400))
    hud.tokenDetails[provider + "/" + busy.id] = (Date(), TokenDetail(context: 40_000, model: "example", contextWindow: nil))
    hud.updateHover()
    precondition(hud.lines[0].bars.contextFraction == 40_000.0 / 258_400)
    precondition(hud.lines[1].bars.contextFraction == nil)
    precondition(hud.rowChats.map(\.id) == [open.id,busy.id] && hud.panel.frame.height == 52)
    precondition(hud.lines[0].bars.agentCount == 1 && hud.lines[0].frame.minY >= hud.lines[1].frame.maxY)
    precondition(hud.detailPanel.isVisible == false)
    hud.suppressHover = false
    hud.pinned = true
    hud.lockedDetail = RowTarget(part: .price, revision: hud.revision, chat: open)
    hud.updateHover()
    precondition(hud.detailPanel.isVisible && hud.rowChats.first?.id == open.id)
    precondition(hud.breakdown.content?.helpers.contains(.init("Auto-review ×1", "3 calls · $0.00")) == true)
    precondition(hud.inlineTokens(nil, helpers: hud.helpers(provider, open.id), loading: false) == "— · 1 sub")
    hud.detailPanel.orderOut(nil)
    hud.panel.orderOut(nil)
    print(provider + " compact and expanded AppKit views passed")
}

let valid = Usage(cost: 1.25, ended: nil, calls: 1, inputTokens: 10, outputTokens: 1, cacheReadTokens: nil)
let unpriced = Usage(cost: nil, ended: nil, calls: 1, inputTokens: nil, outputTokens: nil, cacheReadTokens: nil)
precondition(unpriced.including([valid]).displayCost == "≥$1.25")
hud.reports["claude"] = ["paid":valid]
hud.dailyReports["claude"] = ["paid":valid]
hud.reportTime["claude"] = Date()
hud.applyReports("claude", lifetime: nil, today: nil, overview: nil)
precondition(hud.reports["claude"]?["paid"]?.cost == 1.25 && hud.dailyReports["claude"]?["paid"]?.cost == 1.25)
hud.applyReports("claude", lifetime: [:], today: [:], overview: [:])
precondition(hud.reports["claude"]?.isEmpty == true)

let todayPanel = CostBreakdown.estimate(amount: "$1.25", today: true, counterpart: "$5.00", stats: valid,
    model: "Example", spend: try decode(#"{"unit":"turns","last":0.1,"peak":0.5,"average":0.2,"recent":[[999,0.1]]}"#),
    helpers: combined, now: clock)
precondition(todayPanel.title == "Today’s estimate" && todayPanel.windows.map(\.label) == ["Last 5 min","Last hour","Overall"])
precondition(todayPanel.windows.first?.value == "$0.10" && todayPanel.rates.map(\.value) == ["$0.10","$0.20","$0.50"])
precondition(todayPanel.unit == "Cost per turn" && abs((todayPanel.inputShare ?? 0)-10.0/11.0) < 0.00001)

if CommandLine.arguments.count == 3, CommandLine.arguments[1] == "--preview" {
    let view = hud.breakdown
    let sample = Usage(cost: 8.46, ended: now, calls: 102, inputTokens: 1_072_018, outputTokens: 138_808,
                       cacheReadTokens: 2_110_903, cacheWriteTokens: 0)
    let spend = try decode("""
      {"recent":[[\(now-45),0.17],[\(now-901),2.03]],"unit":"requests","average":0.083,"peak":1,"last":0.17}
      """)
    let model = CostBreakdown.estimate(amount: "$8.46", today: false, counterpart: "$8.46", stats: sample,
                    model: "gemini-4-neon", spend: spend, helpers: combined, now: now)
    let height = view.show(model, width: 336, zoom: 1)
    hud.detailPanel.setContentSize(NSSize(width: 336, height: height))
    hud.detailPanel.contentView!.layoutSubtreeIfNeeded()
    let panelView = hud.detailPanel.contentView!
    guard let rep = panelView.bitmapImageRepForCachingDisplay(in: panelView.bounds) else { fatalError("No bitmap") }
    panelView.cacheDisplay(in: panelView.bounds, to: rep)
    try rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: CommandLine.arguments[2]))
}
