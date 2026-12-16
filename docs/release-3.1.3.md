# Cost Bubble 3.1.3

**Codex on macOS now shows cost inside the main chat’s input bar.** The chip sits between the existing controls, leaving the conversation clear. Opening Side chat, clicking its editor or switching chats keeps Cost Bubble attached to the main conversation.

- See chat cost, context usage and the latest cache hit rate on one line. Click the chip to open the full breakdown, including daily spend.
- As the available space shrinks, labels give way to compact numbers and warning icons. The chip hides while a picker is open or when even the smallest layout cannot fit between controls.
- The context indicator turns amber at 90% and red at the limit. Low cache reuse and idle cache warnings stay visible in compact layouts.

Windows, Linux, Claude Code and Antigravity keep their existing layouts.

Download the matching installer below. Once 3.1.3 is on npm, you can also install or update with Node.js 18 or later.

```sh
npx cost-bubble@3.1.3 install
```

[Illustrated guide and setup instructions](https://github.com/anopows/cost-bubble#install)
