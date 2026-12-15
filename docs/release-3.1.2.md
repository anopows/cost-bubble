# Cost Bubble 3.1.2

**One install command for macOS, Windows and Linux.** With Node.js 18 or later, run the following command to install or update Cost Bubble once 3.1.2 is available on npm.

```sh
npx cost-bubble@3.1.2 install
```

- **macOS 14+** installs the signed, notarized universal app and enables it at login.
- **Windows 10 and 11** uses the per-user installer for x64 or ARM64.
- **Linux** uses the matching Debian package when apt-get is available. Otherwise it installs an AppImage for your account. To choose the AppImage directly, run `npx cost-bubble@3.1.2 install --appimage`.

The npm installer verifies each download against the SHA-256 checksum included with that version. You can also download the native packages below without Node.js. The in-app features are unchanged from 3.1.1.

[Illustrated guide and setup instructions](https://github.com/anopows/cost-bubble#install)
