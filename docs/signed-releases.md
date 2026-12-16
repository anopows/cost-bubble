# Publishing Cost Bubble

Use the same Apple Developer team and bundle identifier (`io.github.anopows.cost-bubble`) for every release. Apple uses the app’s designated requirement to identify it across updates. The transition from the locally signed 0.1.3 app requires a fresh Accessibility grant. Later Developer ID builds should retain it. [Apple’s code identity guide](https://developer.apple.com/documentation/technotes/tn3127-inside-code-signing-requirements)

## Set up the release Mac once

1. Install a **Developer ID Application** certificate with its private key in the release Mac’s Keychain. Run `security find-identity -v -p codesigning` to confirm the identity appears. [Apple’s certificate instructions](https://developer.apple.com/help/account/certificates/create-developer-id-certificates)
2. Run `xcrun notarytool store-credentials "Cost Bubble Notary"` and complete its interactive prompts. Confirm the credentials work with `xcrun notarytool history --keychain-profile "Cost Bubble Notary"`. The signing key and notarization credentials stay on the release Mac. [Apple’s notarization guide](https://developer.apple.com/documentation/security/customizing-the-notarization-workflow)

## Build and publish

Use a clean checkout on `main` and a fresh absolute output directory **outside** the checkout. Run these steps only for an authorized release. Publishing to GitHub and publishing to npm are separate decisions.

1. Set the new version in the root package, v1 Cargo workspace, UI package, Tauri configuration and lockfiles. Update the release notes, the root package’s notes file list and README links. Leave both files in `scripts/` containing release hashes at their old versions for now. Run the workspace and UI tests. Commit the release inputs and push that commit to `main`.
2. **While the five native jobs run**, start the signed build from that same commit. Export `DEVELOPER_ID_APPLICATION` (identity name or fingerprint), `APPLE_TEAM_ID` and `NOTARY_PROFILE`. Set `OUT` to the new absolute output directory and run `scripts/prepare-signed-release.sh "$OUT"`. The script builds a universal app, signs it with hardened runtime and a secure timestamp, submits it to Apple, staples the ticket and verifies Gatekeeper. Allow Keychain access if prompted. Check `notary-result.json`. Keep the checkout unchanged until assembly.
3. Find the successful **Cost Bubble Cross-Platform CI** push run for that commit using `gh run list --workflow v1-ci.yml --branch main --commit "$(git rev-parse HEAD)"`. Run `node scripts/assemble-release.cjs "$OUT" RUN_ID` with its numeric ID. The script checks both source revisions, downloads the four native artifact sets, names the seven downloads in `$OUT/assets`, verifies the Mac ZIP against the signed manifest, generates the checksums and runs `npm pack`. It never pushes or publishes. If a download fails, preserve the partial directory by moving it aside before retrying.
4. Review and commit only `scripts/signed-release.json` and `scripts/SHA256SUMS.txt`. This metadata commit, the matching `release/<version>` branch and the `v<version>` tag do not repeat the build. Push those refs. If any build input changes, start a new candidate. Create a GitHub draft for the tag with the seven files and `SHA256SUMS.txt` from `$OUT/assets`. Compare all uploaded digests before publication and verify the public downloads afterward.
5. Publishing the GitHub release exercises the tagged npm installer on Mac and both Windows and Linux architectures. Check those jobs. On the release Mac, run `npm exec --yes --package="$OUT/cost-bubble-<version>.tgz" -- cost-bubble install` using the actual version. With Accessibility granted, confirm the app starts and clicking the chip opens and closes the breakdown in Codex, Claude Code and Antigravity. Check that it clears the controls below the Claude input and inside the Antigravity toolbar. In Codex, switch chats with Side chat open and check the chip stays on the main input.
6. With npm approval, run `npm publish "$OUT/cost-bubble-<version>.tgz" --access public` on that exact tested archive and complete npm authentication. Confirm `latest` points to the new version, compare the registry tarball to the tested file and exercise `npx cost-bubble@latest install`. Keep all versioned assets available for older npm users.

For an installer-only development check, run `node --test Tests/npm-install.cjs`. Windows runs the PowerShell fixture by default. On another OS set `TEST_PWSH` to a PowerShell executable to include that test. The Linux and PowerShell fixtures simulate downloads and installation.

## Verify an update

Grant Accessibility to the first Developer ID build, open a supported chat, then update to the next signed release. Verify that its pill follows the open chat without changing the Accessibility switch. The installer checks the ZIP checksum, app identifier, Developer ID Application signature, expected Apple team, version, architectures, Gatekeeper assessment, and bundled reader before replacing the previous app. A failed verification aborts the update.

For a local development build, use `./build.sh "/absolute/path/Cost Bubble.app"`. Source installs use ad-hoc signing and can require a new grant.
