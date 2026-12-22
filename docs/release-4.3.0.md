# Cost Bubble 4.3.0

**See what made a chat expensive.** Click the chip and one list explains the cost by cache misses, rereading context, new input, output and agents. Open any row for the details, click an hour to look only at that hour, or switch to **Model**.

- **Totals cover the last 24 hours** instead of starting over at midnight.
- **Cache misses are real misses now.** The old figure counted all new input. It now counts only tokens that were cached before and had to be sent again, with the cause of each miss.
- **Plan limits for Codex and Claude Code** appear in the breakdown and the menu. The chip warns at 75%, or from 50% if your pace would use up the window early. Antigravity limits are optional and ask for permission first.
- **High spending warning** when the last 15 minutes cost far more than usual for you.
- **Better cache idle warning.** It follows the 5-minute or 1-hour cache Claude Code paid for and learns from your own pauses for other models.
- **On macOS**, a clearer menu that updates while open, links that open your chats, a Settings page, and monthly budgets for API keys and gateways such as LiteLLM.

This release also fixes the context figure lagging during long T3 Code turns, Antigravity chats missing from totals when stored in two folders, and temporary files left in the cache folder.

If you enabled automatic npm updates on macOS, run `npm update -g cost-bubble`. The running app checks once a minute, verifies the signed release and restarts automatically.
