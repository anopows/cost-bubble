import AppKit

extension Controller {
    func setActive(_ next: String?) {
        guard active != next else { return }
        active = next
        revision += 1
        scope = nil
        idleSurface = false
        nextIdentity = .distantPast
        nextList = .distantPast
        recentChats = []
        lockedDetail = nil
        hoveredDetail = nil
        detailGraceUntil = .distantPast
        hoverActive = false
        collapseTimer?.invalidate()
        collapseTimer = nil
        notice = nil
        rowChats = []
        suppressHover = false
        header.isHidden = true
        syncZoomHotKeys(active: false)
        syncOutsideClickMonitor(active: false)
        detailPanel.orderOut(nil)
        panel.orderOut(nil)
    }

    func updateIdentity(provider: String, route: String, appID: String) {
        if (provider == "antigravity" || provider == "claude") && route == "new" {
            if !idleSurface || scope != nil {
                scope = nil
                idleSurface = true
                currentTitle = ""
                lockedDetail = nil
                hoveredDetail = nil
                detailGraceUntil = .distantPast
                nextList = .distantPast
            }
            refreshList(provider)
            if !panel.isVisible { panel.orderFrontRegardless() }
            updateHover()
            return
        }
        let now = Date()
        let generation = revision
        guard pendingIdentity != generation, now >= nextIdentity else { return }
        pendingIdentity = generation
        nextIdentity = now.addingTimeInterval(provider == "claude" ? 3 : 0.7)
        DispatchQueue.global(qos: .userInitiated).async {
            let value: Snapshot? = readSnapshot([provider, route, "--identity"])
            DispatchQueue.main.async {
                guard self.revision == generation else { return }
                self.pendingIdentity = nil
                guard !self.hudHidden,
                      NSWorkspace.shared.frontmostApplication?.bundleIdentifier == appID else {
                    self.nextIdentity = Date().addingTimeInterval(0.35)
                    self.scope = nil
                    self.idleSurface = false
                    self.detailPanel.orderOut(nil)
                    self.panel.orderOut(nil)
                    return
                }
                guard let id = value?.id, let label = value?.title else {
                    self.nextIdentity = Date().addingTimeInterval(provider == "claude" ? 3 : 0.7)
                    self.scope = nil
                    if provider == "antigravity" || provider == "codex" || provider == "claude" {
                        // Keep the bubble available on New Chat / unsaved draft screens so background sessions and today's list stay reachable.
                        self.idleSurface = true
                        self.currentTitle = ""
                        self.refreshList(provider)
                        if !self.panel.isVisible { self.panel.orderFrontRegardless() }
                        self.updateHover()
                    } else {
                        self.idleSurface = false
                        self.detailPanel.orderOut(nil)
                        self.panel.orderOut(nil)
                    }
                    return
                }
                if self.scope != id || self.idleSurface {
                    self.navigationTicket += 1
                    self.lockedDetail = nil
                    self.hoveredDetail = nil
                    self.detailGraceUntil = .distantPast
                    self.nextList = .distantPast
                }
                self.idleSurface = false
                self.scope = id
                self.currentTitle = label
                self.refreshList(provider)
                if !self.panel.isVisible { self.panel.orderFrontRegardless() }
                self.updateHover()
            }
        }
    }

    func inclusiveReport(_ raw: [String: Usage], provider: String) -> [String: Usage] {
        // Codex and Antigravity expose independent child-session report rows; Claude uses its own catalog.
        guard provider != "claude", let sessions = activity[provider] else { return raw }
        var result = raw
        for (parent, detail) in sessions {
            let children = (detail.helpers ?? []).compactMap { raw[$0.id] }
            guard !children.isEmpty else { continue }
            let own = raw[parent] ?? Usage(cost: nil, ended: nil, calls: nil, inputTokens: nil,
                                           outputTokens: nil, cacheReadTokens: nil)
            result[parent] = own.including(children)
        }
        return result
    }

    func applyReports(_ provider: String, lifetime: [String: Usage]?, today: [String: Usage]?,
                      overview: [String: SpendDetail]?) {
        if let overview { activity[provider] = overview }
        if let lifetime {
            reports[provider] = inclusiveReport(lifetime, provider: provider)
        } else if reports[provider] == nil { reports[provider] = [:] }
        if let today {
            // Sum raw today costs before folding helpers into parents so subagent spend is counted exactly once.
            let totalSummary: DailyTotal
            if today.isEmpty {
                totalSummary = DailyTotal(cost: 0, partial: false)
            } else {
                let known = today.values.compactMap(\.cost)
                let partial = known.count < today.count || today.values.contains { $0.partialCost == true }
                totalSummary = known.isEmpty
                    ? DailyTotal(cost: nil, partial: false)
                    : DailyTotal(cost: known.reduce(0, +), partial: partial)
            }
            let folded = inclusiveReport(today, provider: provider)
            let childIDs: Set<String>
            if provider != "claude", let sessions = activity[provider] {
                childIDs = Set(sessions.values.flatMap { ($0.helpers ?? []).map(\.id) })
            } else {
                childIDs = []
            }
            let topCount = folded.filter { !childIDs.contains($0.key) && (($0.value.cost ?? 0) > 0 || ($0.value.calls ?? 0) > 0) }.count
            rawDailyTotal[provider] = totalSummary
            rawDailyCount[provider] = topCount
            dailyReports[provider] = folded
            if dailySummary != nil {
                dailySummary?.merging(provider, value: totalSummary)
                updateStatusMenu()
            }
        } else if !Calendar.current.isDateInToday(reportTime[provider] ?? .distantPast) {
            dailyReports[provider] = [:]
            rawDailyTotal.removeValue(forKey: provider)
            rawDailyCount[provider] = 0
        }
    }

    func updateReport(_ provider: String) {
        guard !reportPending.contains(provider),
              Date().timeIntervalSince(reportTime[provider] ?? .distantPast) >= 20 else { return }
        reportPending.insert(provider)
        let needsInitialHelpers = activity[provider] == nil
        DispatchQueue.global(qos: .utility).async {
            let report: [String: Usage]? = readSnapshot(["--report", provider])
            var overview: [String: SpendDetail]? = readSnapshot(["--overview", provider])
            if overview == nil && needsInitialHelpers {
                overview = readSnapshot(["--helpers", provider])
            }
            let snapshot = overview
            let daily: [String: Usage]? = readSnapshot(["--today", provider])
            DispatchQueue.main.async {
                self.applyReports(provider, lifetime: report, today: daily, overview: snapshot)
                self.reportPending.remove(provider)
                self.reportTime[provider] = Date()
                if self.activeProvider == provider { self.updateHover() }
            }
        }
    }

    func refreshDailySummary() {
        guard !dailySummaryPending,
              Date().timeIntervalSince(lastDailySummary) >= 60 else { return }
        dailySummaryPending = true
        DispatchQueue.global(qos: .utility).async {
            let summary: DailySummary? = readSnapshot(["--daily-summary"])
            DispatchQueue.main.async {
                let previousTime = self.lastDailySummary
                self.dailySummaryPending = false
                self.lastDailySummary = Date()
                if var next = summary {
                    // Retain last same-day measurement if an individual provider read failed.
                    if let prev = self.dailySummary, Calendar.current.isDateInToday(previousTime) {
                        if next.codex == nil, let old = prev.codex { next.merging("codex", value: old) }
                        if next.claude == nil, let old = prev.claude { next.merging("claude", value: old) }
                        if next.antigravity == nil, let old = prev.antigravity { next.merging("antigravity", value: old) }
                    }
                    if next != self.dailySummary {
                        self.dailySummary = next
                        self.updateStatusMenu()
                    }
                }
            }
        }
    }
}

extension Controller {
    func requestSpend(_ provider: String, chat: RecentChat) -> SpendDetail? {
        let key = provider + "/" + chat.id
        let cached = spending[key]
        guard !spendInFlight, Date().timeIntervalSince(cached?.time ?? .distantPast) >= 20 else { return cached?.value }
        spendInFlight = true
        DispatchQueue.global(qos: .utility).async {
            let value: SpendDetail? = readSnapshot(["--spend", provider, chat.id])
            DispatchQueue.main.async {
                self.spending[key] = (Date(), value ?? cached?.value)
                self.spendInFlight = false
                self.updateHover()
            }
        }
        return cached?.value
    }

    func refreshTokenDetails(_ provider: String, chats: [RecentChat]) {
        let now = Date()
        let missing = chats.filter { chat in
            let key = provider + "/" + chat.id
            let age = now.timeIntervalSince(tokenDetails[key]?.time ?? .distantPast)
            return age >= (chat.id == scope ? 12 : 60) && !detailPending.contains(key)
        }
        guard !missing.isEmpty else { return }
        let ids = missing.map(\.id)
        for id in ids { detailPending.insert(provider + "/" + id) }
        DispatchQueue.global(qos: .utility).async {
            let values: [String: TokenDetail]? = readSnapshot(["--details", provider] + ids)
            DispatchQueue.main.async {
                for id in ids {
                    let key = provider + "/" + id
                    self.detailPending.remove(key)
                    self.tokenDetails[key] = (Date(), values?[id] ?? self.tokenDetails[key]?.detail)
                }
                if self.activeProvider == provider { self.updateHover() }
            }
        }
    }

    func helpers(_ provider: String, _ id: String) -> [SessionHelper] {
        SessionPresentation.helpers(activity[provider]?[id]?.helpers ?? [],
                                    spending[provider + "/" + id]?.value?.helpers ?? [])
    }

    func inlineTokens(_ detail: TokenDetail?, helpers: [SessionHelper], loading: Bool) -> String {
        let tokens = detail?.context.map { $0.formatted(.number.notation(.compactName)) } ?? (loading ? "…" : "—")
        let count = helpers.filter { !$0.reviewer }.count
        return count > 0 ? tokens + " · " + String(count) + " sub" : tokens
    }

    func refreshList(_ provider: String) {
        let generation = revision
        guard Date() >= nextList, pendingList != generation,
              let route = active?.components(separatedBy: "/").last else { return }
        let now = Date().timeIntervalSince1970
        let activeIDs: [String]
        if provider == "claude" {
            activeIDs = (reports[provider] ?? [:]).compactMap { id, usage in
                (usage.ended ?? 0) >= now - 3600 ? id : nil
            }
        } else {
            activeIDs = (activity[provider] ?? [:]).compactMap { id, usage in
                usage.decayScore(now: now) >= SessionPresentation.burnCutoff ? id : nil
            }
        }
        pendingList = generation
        DispatchQueue.global(qos: .userInitiated).async {
            let chats: [RecentChat]? = readSnapshot(["--list", provider, route] + activeIDs)
            DispatchQueue.main.async {
                guard self.revision == generation else { return }
                self.pendingList = nil
                self.nextList = Date().addingTimeInterval(chats == nil ? 2 : 10)
                if let chats { self.recentChats = chats }
                self.updateHover()
            }
        }
    }
}
