# Cost Bubble 4.3.2

Fixes two remaining cases that caused `≥` (partial cost) markers in T3 Code chats.

- **Effort-suffixed model IDs.** Strips trailing `-minimal`, `-low`, `-medium`, `-high`, `-xhigh`, and `-max` suffixes when looking up model prices (for example, `claude-opus-5-5-high` from Antigravity).
- **Local client commands.** Skips requiring a native billing record for T3 Code turns marked `localCommand: true` (such as `/compact`), which write no billable entry in the Claude Code JSONL log.

If you enabled automatic npm updates on macOS, run `npm update -g cost-bubble`. The running app checks once a minute, verifies the signed release, and restarts automatically.
