# Cost Bubble 4.0.0

**See how much of today’s chat cost came from uncached input.** The new macOS breakdown shows cache miss cost alongside this chat’s spend today, with the provider’s daily total above and lifetime chat cost below.

## In the Mac toolbar

- See the biggest requests and spend by model, including agent calls. Open a section to inspect the numbers.
- A possible full cache miss appears only while the cache is idle. The estimate shows what reprocessing cached input could add to the next request. It never changes the recorded total.
- Larger text and a lower underline make the readout easier to scan. New chats show the provider’s daily spend. A small indicator replaces empty numbers while usage loads.
- Choose menu bar only or enable the in-chat display during setup. You can focus the readout from the menu and open it with Enter or Space.

## More reliable estimates

Identical Claude transcript copies count once. Conflicting main transcripts show unknown usage. The Agents view separates today from all time, and the first recorded request no longer triggers a low-reuse warning.

## Upgrading

If you’re running 3.x, download the installer below or run `npx cost-bubble@4.0.0 install` once the npm package is available. Your existing settings carry over.

Cost Bubble checks for stable updates at launch and hourly. Starting with this version, **Update & restart** in the Mac menu bar verifies and installs the next release in a writable app folder, retaining the previous app for recovery. Windows and Linux users can open the download page from the tray.

[See the new breakdown and installation options](https://github.com/anopows/cost-bubble/tree/v4.0.0#cost-breakdown)
