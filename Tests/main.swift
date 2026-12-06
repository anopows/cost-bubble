import Foundation
import AppKit

let clock = 1000.0
func chat(_ id: String) -> RecentChat { RecentChat(id: id, title: id, updated: clock) }
func decode(_ text: String) throws -> SpendDetail {
    try JSONDecoder().decode(SpendDetail.self, from: Data(text.utf8))
}

// 1. Exponential decay gating, ordering, and opacity
let samples = [
    "old": try decode(#"{"recent":[[400,2.0]]}"#),              // 600s old = 4 half-lives -> 0.125 < 0.15
    "hot": try decode(#"{"recent":[[975,0.60],[995,0.20]]}"#),  // high decay score
    "warm": try decode(#"{"recent":[[980,0.30]]}"#),            // > 0.15
    "tiny": try decode(#"{"recent":[[999,0.01]]}"#),            // < 0.15 cutoff
    "free": try decode(#"{"recent":[[990,0],[1001,100]]}"#),    // zero cost or future event ignored? Wait: +60s grace
    "unpriced": try decode("{}")
]
let candidates = ["old", "tiny", "unpriced", "warm", "hot"].map(chat)
precondition(SessionPresentation.compact(candidates, now: clock) { samples[$0] }.map(\.id) == ["hot", "warm"])
// After 10 minutes (4 half-lives), both decay below cutoff 0.15
precondition(SessionPresentation.compact(candidates, now: clock + 600) { samples[$0] }.isEmpty)
precondition(SessionPresentation.rowOpacity(current: true, expanded: false, decayScore: 0) == 1.0)
let opLow = SessionPresentation.rowOpacity(current: false, expanded: false, decayScore: 0.16)
let opHigh = SessionPresentation.rowOpacity(current: false, expanded: false, decayScore: 1.2)
precondition(opLow >= 0.38 && opHigh > opLow && opHigh <= 0.90)

// 2. Absolute 5-band token colors & bar fill (0-50k, 50-100k, 100-200k, 200-300k, 300k+)
precondition(SessionPresentation.tokenTone(tokens: 25_000) == .mint)
precondition(SessionPresentation.tokenBadgeText(tokens: 25_000) == "0–50k")
precondition(SessionPresentation.tokenTone(tokens: 75_000) == .cyan)
precondition(SessionPresentation.tokenBadgeText(tokens: 75_000) == "50–100k")
precondition(SessionPresentation.tokenTone(tokens: 150_000) == .yellow)
precondition(SessionPresentation.tokenBadgeText(tokens: 150_000) == "100–200k")
precondition(SessionPresentation.tokenTone(tokens: 250_000) == .orange)
precondition(SessionPresentation.tokenBadgeText(tokens: 250_000) == "200–300k")
precondition(SessionPresentation.tokenTone(tokens: 350_000) == .red)
precondition(SessionPresentation.tokenBadgeText(tokens: 350_000) == "300k+")
precondition(abs((SessionPresentation.tokenFill(tokens: 50_000) ?? 0) - 0.25) < 0.001)
precondition(abs((SessionPresentation.tokenFill(tokens: 100_000) ?? 0) - 0.50) < 0.001)
precondition(abs((SessionPresentation.tokenFill(tokens: 200_000) ?? 0) - 0.75) < 0.001)
precondition(abs((SessionPresentation.tokenFill(tokens: 300_000) ?? 0) - 1.00) < 0.001)

// 3. Helpers merging + clickable subagent rows + overflow aggregate
let metadata = [
    SessionHelper(id: "guardian", reviewer: true),
    SessionHelper(id: "worker", reviewer: false, role: "explorer", model: "gpt-6-luna")
]
let usage = [
    SessionHelper(id: "guardian", reviewer: false, cost: 0, calls: 5),
    SessionHelper(id: "worker", reviewer: false, cost: 0.42, calls: 3)
]
let combined = SessionPresentation.helpers(metadata, usage)
precondition(combined.filter { !$0.reviewer }.map(\.id) == ["worker"])
let (subRows, subOverflow) = SessionPresentation.subagentRows(combined, clickable: true)
precondition(subRows.count == 1 && subRows[0].role == "explorer" && subRows[0].clickable && subRows[0].detail == "3 calls · $0.42")
precondition(subOverflow == nil)
let manyHelpers = (1...7).map { SessionHelper(id: "w\($0)", reviewer: false, cost: Double($0) * 0.1, calls: 1, role: "w\($0)") }
let (top5, overflow2) = SessionPresentation.subagentRows(manyHelpers, clickable: true)
precondition(top5.count == 5 && overflow2 == .init("+2 more subagents", "2 calls · $0.30"))
precondition(SessionPresentation.reviewRow(combined) == .init("Auto-review ×1", "5 calls · $0.00"))
print("Decay, hybrid token colors, opacity, and helper tests passed.")

_ = NSApplication.shared
let hud = Controller()
hud.hudHidden = false
hud.configurePanels()

// 4. Adaptive frosted glass verification
precondition(hud.dragSurface.material == .hudWindow)
precondition(hud.dragSurface.blendingMode == .behindWindow)
hud.dragSurface.setGlassStyle(expanded: false)
let minAlpha = hud.dragSurface.scrim.layer?.backgroundColor?.alpha ?? 1
hud.dragSurface.setGlassStyle(expanded: true)
let expAlpha = hud.dragSurface.scrim.layer?.backgroundColor?.alpha ?? 0
precondition(minAlpha > 0 && minAlpha < expAlpha && expAlpha < 1)

// 5. Multiline title normalization & single-row arrow hiding
let multiline = ChatLine(frame: NSRect(x: 0, y: 0, width: 310, height: 20))
let pastedTitle = "Review output\r\n    line two\nline three"
multiline.show(DisplayRow(amount: "$0.19", title: pastedTitle, tooltip: "", current: true,
                          showArrow: false, contextFraction: 0.15, contextTokens: 40_000,
                          agentCount: 0, opacity: 1.0, burnHot: false, cacheWarnPercent: nil), zoom: 1)
multiline.layoutSubtreeIfNeeded()
precondition(multiline.label.stringValue == "Review output line two line three")
precondition(multiline.label.toolTip == pastedTitle)
precondition(multiline.arrow.isHidden == true)
precondition(multiline.label.frame.height > 0 && multiline.bounds.contains(multiline.label.frame))

// 6. Three-provider AppKit render check (compact decay, expanded Today-only, breakdown popover)
let now = Date().timeIntervalSince1970
for provider in ["codex", "antigravity", "claude"] {
    let open = RecentChat(id: "open", title: "Plan the release", updated: now)
    let busy = RecentChat(id: "busy", title: "Review desktop packaging", updated: now)
    let idle = RecentChat(id: "idle", title: "Check the changelog", updated: now)
    let detail = try decode("""
        {"recent":[[\(now - 20),0.40]],"unit":"requests","average":0.10,"peak":0.40,"last":0.40,
         "turns":[0.05,0.08,0.12,0.40],
         "helpers":[{"id":"00000000-0000-4000-a000-000000000099","reviewer":false,"cost":0.20,"calls":2,"role":"worker","model":"test-mini"},
                    {"id":"r","reviewer":true,"cost":0,"calls":3}]}
        """)
    let stats = Usage(cost: 3.58, ended: now, calls: 8, inputTokens: 100_000, outputTokens: 50_000,
                      cacheReadTokens: 80_000, cacheWriteTokens: 0,
                      uncachedCost: 0.90, cachedCost: 0.28, outputCost: 1.80, subagentCost: 0.60)
    hud.active = provider + "/example"
    hud.scope = open.id
    hud.currentTitle = open.title
    hud.recentChats = [idle, busy, open]
    hud.applyReports(provider,
                     lifetime: [open.id: stats, busy.id: stats, idle.id: stats],
                     today: [open.id: stats, busy.id: stats, idle.id: stats],
                     overview: [open.id: detail, busy.id: detail])
    for chat in hud.recentChats {
        let value = chat.id == idle.id ? try decode("{}") : detail
        hud.spending[provider + "/" + chat.id] = (Date(), value)
    }
    hud.nextList = .distantFuture
    hud.lockedDetail = nil
    hud.hoveredDetail = nil
    hud.hoverActive = false
    hud.pinned = false
    hud.suppressHover = true
    hud.pillFrame = CGRect(x: 30, y: 300, width: 336, height: 32)
    hud.panel.setFrame(hud.pillFrame, display: true)
    hud.panel.orderFrontRegardless()
    hud.tokenDetails[provider + "/" + open.id] = (Date(), TokenDetail(context: 40_000, model: "example", contextWindow: 258_400))
    hud.tokenDetails[provider + "/" + busy.id] = (Date(), TokenDetail(context: 40_000, model: "example", contextWindow: nil))
    hud.updateHover()
    precondition(hud.lines[0].bars.contextFraction == 40_000.0 / 258_400)
    precondition(hud.lines[1].bars.contextFraction == nil)
    precondition(hud.rowChats.map(\.id) == [open.id, busy.id] && hud.panel.frame.height == 52)
    precondition(hud.lines[0].arrow.isHidden == false)
    precondition(hud.lines[1].alphaValue < 1.0 && hud.lines[1].alphaValue >= 0.38)
    precondition(hud.lines[0].bars.agentCount == 1 && hud.lines[0].frame.minY >= hud.lines[1].frame.maxY)
    precondition(hud.detailPanel.isVisible == false)
    hud.suppressHover = false
    hud.pinned = true
    hud.lockedDetail = RowTarget(part: .price, revision: hud.revision, chat: open)
    hud.updateHover()
    // Pinned HUD without pointer inside must NOT hold global shortcuts.
    precondition(hud.hotKeysActive == false)
    precondition(hud.detailPanel.isVisible && hud.rowChats.first?.id == open.id)
    precondition(hud.breakdown.content?.costSplit != nil)
    precondition(hud.breakdown.content?.turns.count == 4)
    precondition(hud.breakdown.content?.subagents.first?.clickable == (provider == "codex"))
    let subViews = hud.breakdown.subviews.compactMap { $0 as? ClickableSubagentRow }
    precondition(subViews.count == 1 && subViews[0].isFlipped == true)
    precondition(subViews[0].acceptsFirstMouse(for: nil) == (provider == "codex"))
    if provider == "codex" {
        let row = subViews[0]
        // Hit-test through detailSurface (window contentView) just like real AppKit mouse events.
        let pointInWindow = row.convert(NSPoint(x: row.bounds.midX, y: row.bounds.midY), to: nil)
        let hit = hud.detailSurface.hitTest(pointInWindow)
        precondition(hit === row)
        var clicked = false
        row.onClick = { clicked = true }
        precondition(row.accessibilityPerformPress() == true && clicked == true)
    }
    precondition(hud.breakdown.content?.reviewSummary == .init("Auto-review ×1", "3 calls · $0.00"))
    precondition(hud.inlineTokens(nil, helpers: hud.helpers(provider, open.id), loading: false) == "— · 1 sub")
    hud.detailPanel.orderOut(nil)
    hud.panel.orderOut(nil)
    print(provider + " compact and expanded AppKit views passed")
}

// 7. Partial cost & report retention + cache warning
let valid = Usage(cost: 1.25, ended: nil, calls: 1, inputTokens: 100_000, outputTokens: 1000,
                  cacheReadTokens: 50_000, cacheWriteTokens: 10_000,
                  uncachedCost: 0.90, cachedCost: 0.15, outputCost: 0.20)
let unpriced = Usage(cost: nil, ended: nil, calls: 1, inputTokens: nil, outputTokens: nil, cacheReadTokens: nil)
precondition(unpriced.including([valid]).displayCost == "$1.25")
precondition(valid.cacheHitPercent == 31)
precondition(valid.cacheWarningPercent(contextTokens: 160_000) == 31)
hud.reports["claude"] = ["paid": valid]
hud.dailyReports["claude"] = ["paid": valid]
hud.reportTime["claude"] = Date()
hud.applyReports("claude", lifetime: nil, today: nil, overview: nil)
precondition(hud.reports["claude"]?["paid"]?.cost == 1.25 && hud.dailyReports["claude"]?["paid"]?.cost == 1.25)
hud.applyReports("claude", lifetime: [:], today: [:], overview: [:])
precondition(hud.reports["claude"]?.isEmpty == true)
precondition(hud.rawDailyTotal["claude"] == DailyTotal(cost: 0, partial: false))
hud.applyReports("claude", lifetime: nil, today: ["u": unpriced], overview: nil)
precondition(hud.rawDailyTotal["claude"]?.display == "—")
hud.applyReports("claude", lifetime: nil, today: ["u": unpriced, "p": valid], overview: nil)
precondition(hud.rawDailyTotal["claude"]?.display == "$1.25")

let todayPanel = CostBreakdown.estimate(
    amount: "$1.25", lifetime: "$5.00", stats: valid, model: "Example",
    spend: try decode(#"{"unit":"turns","last":0.1,"peak":0.5,"average":0.2,"turns":[0.1,0.5,0.1],"recent":[[999,2.0]],"buckets":[[700,0.4,0.1,0.2,0.0],[1000,0.2,0.05,0.1,0.1]],"drivers":[{"ts":999,"cost":0.84,"kind":"uncached","label":"Cache miss · 195k fresh"}]}"#),
    helpers: combined, contextTokens: 160_000, subagentsClickable: true, now: clock, pinned: true
)
precondition(todayPanel.title == "Today’s estimate" && todayPanel.windows.map(\.label) == ["Last 5 min", "Last hour", "Lifetime"])
precondition(todayPanel.windows.first?.value == "$2.00" && todayPanel.burnHot == true)
precondition(todayPanel.cacheWarning == true && todayPanel.cacheHitPercent == 31)
precondition(todayPanel.costSplit?.uncached == 0.90 && todayPanel.costSplit?.cached == 0.15)
precondition(todayPanel.buckets.count == 12 && todayPanel.drivers.count == 1 && todayPanel.pinned == true)
// Stale buckets older than 1 hour must age out cleanly.
let stalePanel = CostBreakdown.estimate(
    amount: "$0.00", lifetime: "$5.00", stats: valid, model: "Example",
    spend: try decode(#"{"unit":"turns","last":0.1,"peak":0.5,"average":0.2,"buckets":[[700,0.4,0.1,0.2,0.0]]}"#),
    helpers: [], contextTokens: 160_000, subagentsClickable: false, now: clock + 5000, pinned: false
)
precondition(stalePanel.buckets.isEmpty)
precondition(todayPanel.rates.map(\.value) == ["$0.10", "$0.20", "$0.50"])
precondition(todayPanel.unit == "Cost per turn")

// 8. Simplified 2a Token Popup + Pinned Dismiss Button hit-test
let tokDetail = TokenDetail(context: 342_000, model: "gemini-4-neon", contextWindow: 1_000_000,
                            cachedInput: 267_000, freshInput: 75_000, tierThreshold: 200_000, tierMultiplier: 2.0)
let tokContent = CostBreakdown.tokens(tokDetail, pinned: true)
precondition(tokContent.tokenSummary?.tokens == 342_000 && tokContent.tokenSummary?.tierThreshold == 200_000)
let tokHeight = hud.breakdown.show(tokContent, width: 336, zoom: 1)
precondition(tokHeight > 120 && tokHeight < 220)
let pinBtns = hud.breakdown.subviews.compactMap { $0 as? DismissPinButton }
precondition(pinBtns.count == 1)
hud.detailPanel.setFrame(NSRect(x: 0, y: 0, width: 336, height: tokHeight), display: false)
hud.detailScroll.frame = hud.detailSurface.bounds
let pinPt = pinBtns[0].convert(NSPoint(x: pinBtns[0].bounds.midX, y: pinBtns[0].bounds.midY), to: nil)
precondition(hud.detailSurface.hitTest(pinPt) === pinBtns[0])
var dismissed = false
pinBtns[0].onClick = { dismissed = true }
precondition(pinBtns[0].accessibilityPerformPress() == true && dismissed == true)

// Verify pill labels and driver timestamps never truncate inside their NSTextField frames.
func verifyNoLabelTruncation(in root: NSView, matching values: [String]) {
    var stack = [root]
    var found = Set<String>()
    while let v = stack.popLast() {
        if let tf = v as? NSTextField, values.contains(tf.stringValue) {
            precondition(tf.frame.width >= ceil(tf.intrinsicContentSize.width),
                         "Truncated label \(tf.stringValue): frame \(tf.frame.width) < intrinsic \(tf.intrinsicContentSize.width)")
            found.insert(tf.stringValue)
        }
        stack.append(contentsOf: v.subviews)
    }
    precondition(found == Set(values), "Expected labels \(values), found \(found)")
}
verifyNoLabelTruncation(in: hud.breakdown, matching: ["300k+"])
_ = hud.breakdown.show(todayPanel, width: 336, zoom: 1)
verifyNoLabelTruncation(in: hud.breakdown, matching: ["31% cache · cold input"])

// 9. Antigravity & Codex New Chat (idleSurface): shows active sessions or 1 faint fallback row
let idleAgy = RecentChat(id: "agy-idle", title: "Earlier AGY chat", updated: now - 7200)
let hotAgy = RecentChat(id: "agy-hot", title: "Running AGY chat", updated: now - 5)
hud.active = "antigravity/new"
hud.scope = nil
hud.idleSurface = true
hud.recentChats = [idleAgy]
hud.applyReports("antigravity", lifetime: [:], today: [:], overview: [:])
hud.pinned = false
hud.lockedDetail = nil
hud.hoveredDetail = nil
hud.hoverActive = false
hud.suppressHover = true
hud.panel.orderFrontRegardless()
hud.updateHover()
// With nothing burning, still keeps 1 faint fallback row visible (opacity 0.30) and no arrow.
precondition(hud.rowChats.map(\.id) == ["agy-idle"])
precondition(abs(hud.lines[0].alphaValue - 0.30) < 0.01)
precondition(hud.lines[0].arrow.isHidden == true)

// With a burning background session, shows that session instead of idle fallback.
hud.recentChats = [idleAgy, hotAgy]
hud.applyReports("antigravity", lifetime: [:], today: [:], overview: [
    hotAgy.id: try decode("{\"recent\":[[\(now - 10),0.60]]}")
])
hud.updateHover()
precondition(hud.rowChats.map(\.id) == ["agy-hot"])
precondition(hud.lines[0].alphaValue > 0.35 && hud.lines[0].arrow.isHidden == true)

// Dismissing locked detail clears state and monitor cleanly.
hud.lockedDetail = RowTarget(part: .price, revision: hud.revision, chat: hotAgy)
hud.updateHover()
hud.dismissLockedDetail()
precondition(hud.lockedDetail == nil && hud.outsideClickMonitor == nil)
hud.detailPanel.orderOut(nil)
hud.panel.orderOut(nil)
print("All CostBreakdown, Token Popup, AGY New Chat, and Lock/Unlock tests passed.")
