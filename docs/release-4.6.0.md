# Cost Bubble 4.6.0

Shows how many dollars you have left in each budget and subscription.

- **Left to spend (macOS).** Replaces the limits list in the popover. Each budget and subscription shows what is left and how much a day that allows until the reset. Click a row to see every window and where the amount comes from.
- **Subscriptions in dollars.** Codex, Claude Code and Antigravity only report a percentage. Cost Bubble compares it with your recorded usage at API prices and estimates the rest, rounded. A percentage shows until about 5% of a window has been used, and again after you change plans. If you also use the subscription on another computer or on the web, the estimate is too low.
- **What is left, everywhere.** The chip, the breakdown and the menu bar now show what is left instead of the percentage used, such as **$18 left** or **22% left**. Bars shrink as you spend.
- **Calmer colors.** Low limits, budgets and a full context are amber instead of red. A used-up limit is gray in the lists.

If you enabled automatic npm updates on macOS, run `npm update -g cost-bubble`. The running app checks once a minute, verifies the signed release, and restarts automatically.
