import { defineConfig } from 'vite';

export default defineConfig({
  root: 'ui',
  base: './',
  clearScreen: false,
  server: { port: 5173, strictPort: true },
  // 字型不要轉成 data: 網址，CSP 只允許載入自己的檔案。
  build: { outDir: '../dist', emptyOutDir: true, assetsInlineLimit: 0 },
});
