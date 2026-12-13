# Cost Bubble 3.0

## Above the chat box on macOS

In Codex, Claude Code and Antigravity, a single strip follows the chat box as you resize the window or change panes. It shows the active chat’s estimated cost, the app’s daily total, context usage and the latest cache hit rate. A new chat starts with just the daily total. The strip shrinks to fit narrow panes.

Hover for an overview. Click a number for details, then use **Back to overview**, press **Esc**, or click the same number again. To keep a custom position for one app, drag the bubble and enable **Remember custom position** in its menu.

Click the Mac menu bar total to compare apps and see spending by hour. The menu bar rounds to whole dollars. Open the menu to see cents.

## Explore costs across desktop platforms

- Open the daily total to compare sessions, including the current chat. Select a cost or cache hit rate to inspect that session.
- Check how many tokens remain, how much input the latest request reused, and which requests cost the most.
- New chats pick up the first recorded usage sooner. The spend bar now shows the correct proportions below $1.

Windows and Linux X11 retain the floating two-line layout. On Wayland, a compatible tray shows totals.

## Get the update

Download the installer for your platform from [the 3.0.0 release](https://github.com/anopows/cost-bubble/releases/tag/v3.0.0). On macOS 14 or later with Node.js 18 or later, you can also run `npx cost-bubble@latest install`. Keep Accessibility enabled for Cost Bubble.

Estimates use public API rates. Your subscription or bill may differ. [See the illustrated guide](https://github.com/anopows/cost-bubble#readme).
