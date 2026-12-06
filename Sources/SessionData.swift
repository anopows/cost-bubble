import AppKit
import ApplicationServices

struct Snapshot: Decodable {
    let id: String?
    let title: String?
}

struct DailyTotal: Decodable, Equatable {
    let cost: Double?
    let partial: Bool

    var display: String {
        formattedCost(cost, pending: false)
    }
}

struct DailySummary: Decodable, Equatable {
    var codex: DailyTotal?
    var claude: DailyTotal?
    var antigravity: DailyTotal?
    var total: DailyTotal

    mutating func merging(_ provider: String, value: DailyTotal) {
        switch provider {
        case "codex": codex = value
        case "claude": claude = value
        case "antigravity": antigravity = value
        default: return
        }
        let entries = [codex, claude, antigravity]
        let known = entries.compactMap { $0?.cost }
        let anyMissing = entries.contains { $0 == nil || $0?.cost == nil }
        let anyPartial = entries.contains { $0?.partial == true }
        total = known.isEmpty
            ? DailyTotal(cost: nil, partial: false)
            : DailyTotal(cost: known.reduce(0, +), partial: anyPartial || anyMissing)
    }
}

struct Usage: Decodable {
    let cost: Double?
    let ended: Double?
    let calls: Int?
    let inputTokens: Int?
    let outputTokens: Int?
    let cacheReadTokens: Int?
    var cacheWriteTokens: Int? = nil
    var partialCost: Bool? = nil
    var uncachedCost: Double? = nil
    var cachedCost: Double? = nil
    var outputCost: Double? = nil
    var subagentCost: Double? = nil
    var cacheMissOverhead: Double? = nil

    var displayCost: String {
        formattedCost(cost, pending: false)
    }

    var totalPromptTokens: Int {
        (inputTokens ?? 0) + (cacheReadTokens ?? 0) + (cacheWriteTokens ?? 0)
    }

    var cacheHitPercent: Int? {
        guard let cached = cacheReadTokens, totalPromptTokens > 0 else { return nil }
        return Int((Double(cached) * 100.0 / Double(totalPromptTokens)).rounded())
    }

    func cacheWarningPercent(contextTokens: Int?) -> Int? {
        guard let pct = cacheHitPercent, pct < 60 else { return nil }
        guard (contextTokens ?? 0) >= 80_000 || totalPromptTokens >= 150_000 else { return nil }
        return pct
    }

    func including(_ children: [Usage]) -> Usage {
        guard !children.isEmpty else { return self }
        func total<T: AdditiveArithmetic>(_ field: KeyPath<Usage, T?>) -> T? {
            guard let parent = self[keyPath: field] else { return nil }
            return children.compactMap { $0[keyPath: field] }.reduce(parent, +)
        }
        let known = ([self] + children).compactMap(\.cost)
        let partial = known.count < children.count + 1 || ([self] + children).contains { $0.partialCost == true }
        let sum = known.reduce(0, +)
        let estimated = known.isEmpty || (partial && sum == 0) ? nil : sum
        let childSpend = children.compactMap(\.cost).reduce(0, +)
        let mergedSub = (subagentCost ?? 0) + childSpend
        let overheads = ([self] + children).compactMap(\.cacheMissOverhead)
        let mergedOverhead = overheads.isEmpty ? nil : overheads.reduce(0, +)
        return Usage(cost: estimated, ended: ended, calls: total(\.calls), inputTokens: total(\.inputTokens),
                     outputTokens: total(\.outputTokens), cacheReadTokens: total(\.cacheReadTokens),
                     cacheWriteTokens: total(\.cacheWriteTokens), partialCost: partial,
                     uncachedCost: uncachedCost, cachedCost: cachedCost, outputCost: outputCost,
                     subagentCost: mergedSub > 0 ? mergedSub : nil,
                     cacheMissOverhead: mergedOverhead)
    }
}

struct TokenDetail: Decodable {
    let context: Int?
    let model: String?
    let contextWindow: Int?
    var cachedInput: Int? = nil
    var freshInput: Int? = nil
    var tierThreshold: Int? = nil
    var tierMultiplier: Double? = nil

    var fraction: Double? {
        guard let context, context >= 0, let contextWindow, contextWindow > 0 else { return nil }
        return min(1, Double(context) / Double(contextWindow))
    }

    var windowDescription: String {
        guard let fraction, let contextWindow else { return "Context window unavailable" }
        return "\(fraction.formatted(.percent.precision(.fractionLength(0)))) of \(contextWindow.formatted()) tokens"
    }
}

struct RecentChat: Decodable, Equatable {
    let id: String
    let title: String
    let updated: Double?
    var route: String? = nil
}

struct DisplayRow: Equatable {
    let amount: String
    let title: String
    let tooltip: String
    let current: Bool
    let showArrow: Bool
    let contextFraction: Double?
    let contextTokens: Int?
    let agentCount: Int
    let opacity: CGFloat
    let burnHot: Bool
    let cacheWarnPercent: Int?
}

func usageTip(_ usage: Usage?, amount: String) -> String {
    var parts = ["Today’s estimate  " + amount]
    if let calls = usage?.calls { parts.append("\(calls.formatted()) model calls") }
    if let input = usage?.inputTokens, let output = usage?.outputTokens {
        parts.append("\(input.formatted()) input · \(output.formatted()) output tokens")
    }
    if let cached = usage?.cacheReadTokens, cached > 0 {
        if let pct = usage?.cacheHitPercent {
            parts.append("\(cached.formatted()) cache-read tokens (\(pct)% cache hit)")
        } else {
            parts.append("\(cached.formatted()) cache-read tokens")
        }
    }
    return parts.joined(separator: "\n")
}

func formattedCost(_ value: Double?, pending: Bool) -> String {
    guard let value else { return pending ? "…" : "—" }
    if value == 0 { return "$0.00" }
    return value < 0.01 ? "<$0.01" : String(format: "$%.2f", value)
}

func formattedCompactTokens(_ count: Int) -> String {
    let n = max(0, count)
    if n >= 1_000_000 { return String(format: "%.1fM", Double(n) / 1_000_000.0) }
    if n >= 10_000 { return "\(Int((Double(n) / 1000.0).rounded()))k" }
    if n >= 1_000 { return String(format: "%.1fk", Double(n) / 1000.0) }
    return "\(n)"
}

func pythonExecutable() -> URL {
    var candidates: [String] = []
    if let configured = ProcessInfo.processInfo.environment["PYTHON_BIN"], configured.hasPrefix("/") {
        candidates.append(configured)
    }
    candidates += ["/opt/homebrew/bin/python3", "/usr/local/bin/python3", "/usr/bin/python3"]
    for path in candidates where FileManager.default.isExecutableFile(atPath: path) {
        return URL(fileURLWithPath: path)
    }
    return URL(fileURLWithPath: "/usr/bin/python3")
}

func readSnapshot<T: Decodable>(_ arguments: [String]) -> T? {
    guard let reader = Bundle.main.url(forResource: "session_cost", withExtension: "py") else { return nil }
    let process = Process(), pipe = Pipe()
    process.executableURL = pythonExecutable()
    process.arguments = ["-B", reader.path] + arguments
    process.standardOutput = pipe
    process.standardError = FileHandle.nullDevice
    do { try process.run() } catch { return nil }
    let data = pipe.fileHandleForReading.readDataToEndOfFile()
    process.waitUntilExit()
    guard process.terminationStatus == 0 else { return nil }
    return try? JSONDecoder().decode(T.self, from: data)
}
