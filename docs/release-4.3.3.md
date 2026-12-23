# Cost Bubble 4.3.3

Keeps the in-chat cost chip visible on uncovered background windows on macOS and scopes Antigravity quota alerts by model family.

- **Uncovered background windows (macOS).** Keeps the chip visible when Codex, Claude Code, Antigravity, or T3 Code is visible beside another window or on a second display, updating live while you work elsewhere. Automatically hides the chip if another window covers it, collapses any open breakdown when the AI app loses focus, and disables panel hotkeys while unfocused.
- **Model-family Antigravity quota warnings.** Scopes Antigravity quota alerts to the active model's pool (`Gemini` vs `Claude and GPT`) so an exhausted third-party pool no longer triggers a red `Antigravity 100%` warning on the chip while using a Gemini model, or in the menu bar while Gemini still has headroom. Also keeps limit percentages on a single line.

If you enabled automatic npm updates on macOS, run `npm update -g cost-bubble`. The running app checks once a minute, verifies the signed release, and restarts automatically.
