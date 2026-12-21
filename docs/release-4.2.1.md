# Cost Bubble 4.2.1

Cost Bubble now includes built-in pricing for **Claude Opus 5.6** (standard and 2× fast mode) and **Claude Sonnet 5.6**, and automatically refreshes its LiteLLM pricing cache (at most once every 30 minutes) when an active session uses a newly launched model instead of waiting up to 24 hours.

On macOS, **Claude Code** stays in the sleek inline Underline style across more layouts:
- Centered New Session composers and their lower toolbar rows are now detected automatically, placing `Today` between **Local** and the model selector.
- When a git branch fills the footer row, Cost Bubble places the same transparent inline chip in the open span of Claude Code’s top **Session tools** bar instead of falling back to a wide floating bar above the input.
- The floating composer fallback now uses the same neutral surface and omits the `/ —` placeholder when a context limit is unavailable.

If you enabled automatic npm updates on macOS, run `npm update -g cost-bubble`. The running app checks once a minute, verifies the signed release and restarts automatically.
