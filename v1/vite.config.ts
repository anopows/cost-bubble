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
        tray: resolve(__dirname, 'tray.html'),
        access: resolve(__dirname, 'access.html'),
      },
    },
  },
});
