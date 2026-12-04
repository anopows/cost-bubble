import AppKit

extension Controller {
    func setActive(_ next: String?) {
        guard active != next else { return }
        active = next
        revision += 1
        scope = nil
        nextIdentity = .distantPast
        nextList = .distantPast
        recentChats = []
        lockedDetail = nil
        notice = nil
        rowChats = []
        suppressHover = false
        header.isHidden = true
        detailPanel.orderOut(nil)
        panel.orderOut(nil)
    }

    func updateIdentity(provider: String, route: String, appID: String) {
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
                guard NSWorkspace.shared.frontmostApplication?.bundleIdentifier == appID,
                      let id = value?.id, let label = value?.title else {
                    self.nextIdentity = Date().addingTimeInterval(0.35)
                    self.scope = nil
                    self.detailPanel.orderOut(nil)
                    self.panel.orderOut(nil)
                    return
                }
                if self.scope != id && provider == "codex" {
                    self.navigationTicket += 1
                    self.lockedDetail = nil
                    self.nextList = .distantPast
                }
                self.scope = id
                self.currentTitle = label
                self.refreshList(provider)
                if !self.panel.isVisible { self.panel.orderFrontRegardless() }
                self.updateHover()
            }
        }
    }

    func inclusiveReport(_ raw: [String: Usage], provider: String) -> [String: Usage] {
        // Claude's explanation includes helper calls. The other providers export separate session rows.
        guard provider != "claude", let sessions = activity[provider] else { return raw }
        var result = raw
        for (parent, detail) in sessions {
            guard let own = raw[parent], let helpers = detail.helpers, !helpers.isEmpty else { continue }
            result[parent] = own.including(helpers.compactMap { raw[$0.id] })
        }
        return result
    }

    func updateReport(_ provider: String) {
        guard !reportPending.contains(provider),
              Date().timeIntervalSince(reportTime[provider] ?? .distantPast) >= 20 else { return }
        reportPending.insert(provider)
        DispatchQueue.global(qos: .utility).async {
            let report: [String: Usage]? = readSnapshot(["--report", provider])
            let overview: [String: SpendDetail]? = readSnapshot(["--overview", provider])
            let daily: [String: Usage]? = readSnapshot(["--today", provider])
            DispatchQueue.main.async {
                self.activity[provider] = overview ?? [:]
                self.reports[provider] = self.inclusiveReport(report ?? [:], provider: provider)
                self.dailyReports[provider] = self.inclusiveReport(daily ?? [:], provider: provider)
                self.reportPending.remove(provider)
                self.reportTime[provider] = Date()
                if self.activeProvider == provider { self.updateHover() }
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
                self.spending[key] = (Date(), value)
                self.spendInFlight = false
                self.updateHover()
            }
        }
        return cached?.value
    }

    func requestDetail(_ provider: String, chat: RecentChat) -> TokenDetail? {
        let key = provider + "/" + chat.id
        if let value = tokenDetails[key], Date().timeIntervalSince(value.time) < 12 { return value.detail }
        if detailPending.insert(key).inserted {
            DispatchQueue.global(qos: .utility).async {
                let value: TokenDetail? = readSnapshot(["--detail", provider, chat.id])
                DispatchQueue.main.async {
                    self.detailPending.remove(key)
                    self.tokenDetails[key] = (Date(), value)
                    self.updateHover()
                }
            }
        }
        return tokenDetails[key]?.detail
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
        pendingList = generation
        DispatchQueue.global(qos: .userInitiated).async {
            let chats: [RecentChat]? = readSnapshot(["--list", provider, route])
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
