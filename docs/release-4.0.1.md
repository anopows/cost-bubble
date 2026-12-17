# Cost Bubble 4.0.1

Fixes a Mac issue where **Update & restart** could leave the in-chat display running without its menu bar item. Cost Bubble now starts the updated interface in a fresh process.

Cost Bubble now follows the selected Codex desktop chat when the browser sidebar log is stale. This fixes incorrect costs, token counts and false **Cache idle** warnings during an active chat.

From 4.0.0, open Cost Bubble in the menu bar, choose **Check again** if needed, then **Update & restart**. The menu item may disappear briefly while the app starts. If macOS hides it, expand the hidden menu bar items.

From 3.x, use the installer below or run `npx cost-bubble@4.0.1 install` once the npm package is available. Existing settings carry over.
