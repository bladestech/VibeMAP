import { defineConfig } from 'vite';
import { readFileSync } from 'node:fs';

const pkg = JSON.parse(readFileSync(new URL('./package.json', import.meta.url), 'utf-8')) as { version: string };

export default defineConfig({
  base: './',
  define: { __APP_VERSION__: JSON.stringify(pkg.version) },
  build: {
    target: 'es2022',
    outDir: 'dist',
    emptyOutDir: true,
    assetsInlineLimit: 0,
    cssMinify: true,
    reportCompressedSize: true
  },
  worker: {
    format: 'es'
  },
  // `npm run dev` against a real backend: VIBEMAP_API=http://127.0.0.1:8100 npm run dev
  server: process.env.VIBEMAP_API
    ? {
        proxy: {
          '/api': { target: process.env.VIBEMAP_API, changeOrigin: true },
          '/tiles': { target: process.env.VIBEMAP_API, changeOrigin: true },
          '/branding': { target: process.env.VIBEMAP_API, changeOrigin: true }
        }
      }
    : undefined
});