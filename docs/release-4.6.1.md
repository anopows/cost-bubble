# Cost Bubble 4.6.1

Fixes Antigravity quota pools and small dollar estimates introduced in 4.6.0.

- **Keep Antigravity’s Gemini pool visible.** An active Claude and GPT pool no longer replaces Gemini as the headline Antigravity limit when Gemini is at 100% left.
- **Count the opening Antigravity request.** Antigravity records calls at request start while its quota reset is stamped when the request completes, so the first request of a fresh window now counts toward its learned dollar value.
- **Keep learned history across idle windows.** Rolling `5-hour` windows at 0% used no longer push empty entries that evict earlier learned periods.
- **Avoid contradictory small estimates.** Dollar estimates require at least $1 of local spend and a $2 implied limit, never show `$0` before a limit is exhausted (`<$1` instead), and show cents in the estimate note below $10.

If you enabled automatic npm updates on macOS, run `npm update -g cost-bubble`. The running app checks once a minute, verifies the signed release, and restarts automatically.
