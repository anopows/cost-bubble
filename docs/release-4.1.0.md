# Cost Bubble 4.1.0

On macOS you can now update Cost Bubble alongside your other global npm packages. Once 4.1.0 is available on npm, opt in once with the following commands.

```sh
npm install -g cost-bubble@latest
cost-bubble install --follow-npm
```

Run `npm update -g` as usual. The login app checks the installed package once a minute and on startup. It verifies the matching signed Mac release, keeps a backup and restarts automatically. No npm install scripts are required. If you change npm prefixes, repeat setup.

To return to manual updates, run `cost-bubble install` without the flag. The existing menu and `npx cost-bubble@latest install` still work. Windows and Linux installation is unchanged.
