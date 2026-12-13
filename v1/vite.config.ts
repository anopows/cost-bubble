import { defineConfig } from 'vite';
import { resolve } from 'node:path';

export default defineConfig({
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
  },
  build: {
    target: 'es2022',
    outDir: 'dist',
    rollupOptions: {
      input: {
        pill: resolve(__dirname, 'index.html'),
        detail: resolve(__dirname, 'detail.html'),
        tray: resolve(__dirname, 'tray.html'),
      },
    },
  },
});
