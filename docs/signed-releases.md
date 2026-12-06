# Publishing a signed macOS release

Use the same Apple Developer team and bundle identifier (`io.github.anopows.cost-bubble`) for every release. Apple uses the app’s designated requirement to identify it across updates. The transition from the locally signed 0.1.3 app requires a fresh Accessibility grant. Later Developer ID builds should retain it. [Apple’s code identity guide](https://developer.apple.com/documentation/technotes/tn3127-inside-code-signing-requirements)

## Set up the release Mac once

1. Install a **Developer ID Application** certificate with its private key in the release Mac’s Keychain. Run `security find-identity -v -p codesigning` to confirm the identity appears. [Apple’s certificate instructions](https://developer.apple.com/help/account/certificates/create-developer-id-certificates)
2. Run `xcrun notarytool store-credentials "Cost Bubble Notary"` and complete its interactive prompts. Confirm the credentials work with `xcrun notarytool history --keychain-profile "Cost Bubble Notary"`. The signing key and notarization credentials stay on the release Mac. [Apple’s notarization guide](https://developer.apple.com/documentation/security/customizing-the-notarization-workflow)

## Build and publish

1. Set the new version in the root npm package, v1 Cargo workspace, UI package, Tauri configuration and lockfiles, and run the Rust workspace tests. Export `DEVELOPER_ID_APPLICATION` (the identity name or fingerprint), `APPLE_TEAM_ID` and `NOTARY_PROFILE` (the profile name above).
2. Run `scripts/prepare-signed-release.sh /absolute/path/to/new-output-directory`. This builds one universal app for Intel and Apple Silicon, signs with hardened runtime and a secure timestamp, submits it to Apple, staples the ticket, and verifies the result with Gatekeeper. Allow the signing prompt in Keychain if required. Review the notarization result in the output directory.
3. Copy the generated `signed-release.json` to `scripts/signed-release.json`. This file contains the release version, Apple Team ID and SHA-256 of the final ZIP. Commit it with the release changes and tag that commit `v<version>`. Run `npm pack --pack-destination /absolute/path/to/new-output-directory`. The npm tarball carries the manifest and installer. Keep the signed ZIP beside the tarball.
4. Push the commit and tag. Create the GitHub release for that tag and attach **Cost-Bubble-macOS.zip** from the output directory, both Windows installers, both Linux Debian packages and AppImages, and their SHA-256 checksums. Re-download it and confirm its SHA-256 matches the committed manifest. Run the packed npm installer on a Mac using `npm exec --yes --package=/absolute/path/to/cost-bubble-<version>.tgz -- cost-bubble install`. Confirm the app starts and its token hover works with Accessibility granted.
5. Publish that tested tarball with `npm publish /absolute/path/to/cost-bubble-<version>.tgz --access public`. Confirm the registry’s `latest` version, then exercise `npx cost-bubble@latest install`. Keep each GitHub release ZIP available at its original versioned URL so older npm versions remain installable.

## Verify an update

Grant Accessibility to the first Developer ID build, open a supported chat, then update to the next signed release. Verify that its pill follows the open chat without changing the Accessibility switch. The installer checks the ZIP checksum, app identifier, Developer ID Application signature, expected Apple team, version, architectures, Gatekeeper assessment, and bundled reader before replacing the previous app. A failed verification aborts the update.

For a local development build, use `./build.sh "/absolute/path/Cost Bubble.app"`. Source installs use ad-hoc signing and can require a new grant.
