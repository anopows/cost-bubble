# Cost Bubble 4.2.1

Cost Bubble now includes built-in pricing for **Claude Opus 5.6** (standard and 2× fast mode) and **Claude Sonnet 5.6**, and automatically refreshes its LiteLLM pricing cache (at most once every 30 minutes) when an active session uses a newly launched model instead of waiting up to 24 hours.

On macOS, Claude Code’s centered New Session composer and its lower toolbar row are now detected automatically, placing the compact daily readout between **Local** and the model selector instead of falling back to the top-left floating pill.

If you enabled automatic npm updates on macOS, run `npm update -g cost-bubble`. The running app checks once a minute, verifies the signed release and restarts automatically.
