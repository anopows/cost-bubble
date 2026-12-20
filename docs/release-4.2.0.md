# Cost Bubble 4.2.0

Cost Bubble now follows **T3 Code** chats. On macOS, click the numbers in the main chat toolbar to see the breakdown. On Windows and Linux X11, hover over the floating bubble. T3 Code also has its own row in the tray.

When a T3 Code chat sends work to a subagent, its cost stays with the parent chat even if the subagent uses another provider. Each call counts once in the daily total, under T3 Code.

Cost Bubble now picks up Antigravity requests recorded only in step metadata. Running a turn or interrupting one with complete usage records no longer adds a misleading ≥ to the total.

If you enabled automatic npm updates on macOS, run `npm update -g cost-bubble`. The running app checks once a minute, verifies the signed release and restarts automatically.
