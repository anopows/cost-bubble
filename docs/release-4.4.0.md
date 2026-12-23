# Cost Bubble 4.4.0

Gives shared gateways their own budget and lets you decide which providers count in dollars.

- **Custom providers.** Finds the providers in your Codex `config.toml` and the custom endpoint in Claude Code’s `settings.json`. On macOS, each can have its own monthly budget in Settings, counted across every app that uses it. The budget shows in the menu bar popover and in chats that run through that provider.
- **Billing is your choice (macOS).** Everything counts at public API prices by default. Under **Settings → Providers** you can mark a provider as **Quota** or **Free** to leave it out of dollar totals, burn rate and budgets.
- **Same as.** Link two entries that share one budget, for example when Codex uses a local proxy and Claude Code connects directly.
- **Model prefixes.** If a gateway names models like `team/model`, you can bill each such group apart.

If you enabled automatic npm updates on macOS, run `npm update -g cost-bubble`. The running app checks once a minute, verifies the signed release, and restarts automatically.
