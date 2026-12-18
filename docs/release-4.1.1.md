# Cost Bubble 4.1.1

On macOS, Cost Bubble could show “New chat” and the daily total in the title bar when you opened Dot or another page without a chat input. It now waits for a message box before showing the bubble on pages where Codex provides no thread ID.

New chats still show today’s total beside the input. When Codex provides a thread ID, the bubble can still appear in the title bar while the input is unavailable.

If you enabled automatic npm updates in 4.1.0, run `npm update -g cost-bubble`. The running Mac app checks once a minute, verifies the signed release and restarts automatically.
