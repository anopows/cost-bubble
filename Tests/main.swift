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
precondition(SessionPresentation.helperNotes(combined) == ["Subagents · 1 · —", "Auto-review · 1 · 5 calls · $0.00"])
print("Shared compact rows, expiry, helper dots and cost expansion passed.")

import AppKit

_ = NSApplication.shared
let hud = Controller()
hud.configurePanels()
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
    hud.updateHover()
    precondition(hud.rowChats.map(\.id) == [open.id,busy.id] && hud.panel.frame.height == 52)
    precondition(hud.lines[0].bars.agentCount == 1 && hud.lines[0].frame.minY >= hud.lines[1].frame.maxY)
    precondition(hud.detailPanel.isVisible == false)
    hud.suppressHover = false
    hud.pinned = true
    hud.lockedDetail = RowTarget(part: .price, revision: hud.revision, chat: open)
    hud.updateHover()
    precondition(hud.detailPanel.isVisible && hud.rowChats.first?.id == open.id)
    precondition(hud.detailSpend.stringValue.contains("Auto-review · 1 · 3 calls · $0.00"))
    precondition(hud.inlineTokens(nil, helpers: hud.helpers(provider, open.id), loading: false) == "— · 1 sub")
    hud.detailPanel.orderOut(nil)
    hud.panel.orderOut(nil)
    print(provider + " compact and expanded AppKit views passed")
}
