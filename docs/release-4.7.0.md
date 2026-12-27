# Cost Bubble 4.7.0

**Track a ChatGPT session on macOS.** Choose **Track ChatGPT session → Start** from the menu bar. Choose **Finish** to see how many percentage points you used in each allowance window. Cost Bubble asks OpenAI for account limits through the signed-in CLI bundled with ChatGPT or Codex in `/Applications`. It keeps the readings in memory and needs no chat text.

**Separate concurrent Codex work.** When there is enough history, the meter estimates the share used by local Codex calls and subtracts it from the shared change. The remainder includes other devices and cloud work. It cannot identify a specific conversation. Resets, missing prices or limited history can prevent a split. Native Codex calls recorded under OpenAI now count toward allowance estimates.

**Shorter provider names.** Subscription limits show ChatGPT, Claude and Gemini. Spending, chat lists and app budgets keep the names Codex, Claude Code and Antigravity. Existing budgets, custom names and T3 Code settings carry over.

Update with `npm update -g cost-bubble` if your Mac follows the global npm installation. For other installations, use `npx cost-bubble@latest install`.
