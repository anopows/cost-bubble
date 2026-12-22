# Cost Bubble 4.3.1

Fixes pricing and provider display when switching models across providers inside T3 Code.

- **Gemini Helium pricing.** Maps Antigravity's `gemini-4-helium` model ID to LiteLLM's `gemini-helium` pricing and adds `gemini-helium` to the bundled snapshot. Calls on Gemini Helium now appear in the chat cost total, hourly bars, and **Model** breakdown instead of marking the chat as partial (`≥`).
- **Cache lifetime after switching providers.** Stops carrying Claude's recorded 1-hour (or 5-minute) cache lifetime onto non-Claude models in the same T3 Code chat.
- **Immediate breakdown refresh and inline Antigravity approval.** Refreshes the chat timeline as soon as the session report sees new calls, updates `antigravity_allowed` immediately when toggled if the engine lock is free, and shows Antigravity limits as a greyed-out clickable row with an inline approval prompt in the chat panel when a chat uses Antigravity while those limits are off.

If you enabled automatic npm updates on macOS, run `npm update -g cost-bubble`. The running app checks once a minute, verifies the signed release, and restarts automatically.
