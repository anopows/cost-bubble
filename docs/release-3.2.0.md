# Cost Bubble 3.2.0

**Underline for Codex on macOS** puts session cost, context tokens and the latest cache hit rate directly in the input bar. A thin blue line under the token count shows how much of the context window you’ve used. Click the numbers for the limit, percentage and full cost breakdown.

- At 90% context usage, the line turns amber and a triangle appears. Both turn red at the limit.
- A down arrow flags low cache reuse. A moon flags an idle cache and keeps the last measured hit rate visible.
- With Side chat open, labels give way to the three numbers. In tighter spaces the warning icons take priority.

Windows, Linux, other providers and manually positioned bubbles keep their existing layouts.

Download the installer for your platform below. To update through npm once the package is available, run `npx cost-bubble@3.2.0 install`.
