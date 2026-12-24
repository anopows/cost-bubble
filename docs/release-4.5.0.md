# Cost Bubble 4.5.0

Shows what you spent today, week by week or of all time, and reads GitHub Copilot’s monthly limit.

- **Periods (macOS).** The menu bar now shows today’s spend instead of the last 24 hours. A day starts at 03:00, so late work stays together. The popover switches between **Today**, **7d**, **Week**, **Month** and **All**, and pointing at a bar shows its cost at once. The chip beside a chat still covers 24 hours.
- **GitHub Copilot limits.** Off by default. When you turn it on, Cost Bubble uses the Copilot sign-in on this computer to read your monthly allowance from GitHub every five minutes.
- **One billing page (macOS).** **Billing & budgets** replaces the two separate lists in Settings. Model prefixes sit under the gateway they belong to. Apps that are not installed stay out of the way.
- **Quieter limits (macOS).** A provider you have not used for 30 minutes turns gray and no longer warns in the menu bar. With several limits, the warning names the one it is about. Antigravity’s separate Claude and GPT allowance is folded into one line.
- **Fewer ≥ totals.** Antigravity’s orchestrator and worker models and Claude models on Bedrock now have a price, so totals can rise. Usage you marked as quota or free no longer makes a total look incomplete.
- **Accessibility setup (macOS).** A small window stays open next to System Settings while you allow access.

If you enabled automatic npm updates on macOS, run `npm update -g cost-bubble`. The running app checks once a minute, verifies the signed release, and restarts automatically.
