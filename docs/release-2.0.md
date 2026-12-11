# What’s new in Cost Bubble 2.0

The bubble now shows today’s estimate for your active chat above the daily total for the same app. Beside it you’ll see how many tokens the conversation uses and how many the model can hold. When the day changes at local midnight, spending resets and cache warnings still use the last request.

## Explore a conversation

Hover over the bubble to see the cost of new input, cached input, model output and work done by other agents. Select **Agents** for individual contributions or **Top driver** for today’s most expensive requests.

Click the daily total to compare chats. Open **Thread details** for recent costs and the total since the conversation began.

## Cache signals

- **Low cache reuse** appears when the latest main call has at least 50,000 input tokens and fewer than 60% were cache reads. A new prompt can legitimately have low reuse.
- **Cache idle** appears after 30 minutes without a newer main call when the last cached prefix would cost at least one extra cent to rewrite. The low reuse warning takes priority. Local logs cannot confirm the server’s expiry time.
- **Est. cache-miss overhead** is already included in spend. It compares uncached input, including new text, with cache reads. **Full rewrite** estimates the extra cost of losing the last cached prefix at the observed model and speed. It excludes new text and output.

## Coverage

Claude Code logs can omit the context limit. Antigravity’s tiered Flash identifier uses the corresponding base Flash price when a specific rate is absent. A dash indicates missing data and ≥ marks a known subtotal when pricing is incomplete. Cost Bubble excludes the identified account-scoped Codex guardian running the automatic review model. Other reviewers and paid helpers still count.

The overlay follows supported desktop windows. CLI usage can contribute to the provider totals. Linux uses X11 for the overlay and a compatible tray on Wayland. Existing installations can rebuild their local usage cache on first launch.
