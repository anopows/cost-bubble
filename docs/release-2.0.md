# Cost Bubble 2.0 · Twin stacks

The bubble now answers two questions at a glance. How much has this thread cost today, and how much context is it using? The second line shows the daily total for the same provider and the reported context limit. At local midnight spend resets and the latest main call stays available for cache warnings.

## A closer look

Hover for Pocket. The spend bar separates fresh input and cache writes, cache reads, output and agent spend. Select **Agents** to inspect helpers or **Top driver** to see today’s highest-cost calls. The daily total opens other threads. Lifetime totals and recent costs live in **Thread details**.

## Cache signals

- **Low cache reuse** appears when the latest main call has at least 50,000 input tokens and fewer than 60% were cache reads. A new prompt can legitimately have low reuse.
- **Cache idle** appears after 30 minutes without a newer main call when the last cached prefix would cost at least one extra cent to rewrite. The low reuse warning takes priority. Local logs cannot confirm the server’s expiry time.
- **Est. cache-miss overhead** is already included in spend. It compares uncached input, including new text, with cache reads. **Full rewrite** estimates the extra cost of losing the last cached prefix at the observed model and speed. It excludes new text and output.

## Coverage

Claude Code logs can omit the context limit. Antigravity’s tiered Flash identifier uses the corresponding base Flash price when a specific rate is absent. A dash indicates missing data and ≥ marks a known subtotal when pricing is incomplete. Cost Bubble excludes the identified account-scoped Codex guardian running the automatic review model. Other reviewers and paid helpers still count.

The overlay follows supported desktop windows. CLI usage can contribute to the provider totals. Linux uses X11 for the overlay and a compatible tray on Wayland. Existing installations can rebuild their local usage cache on first launch.
