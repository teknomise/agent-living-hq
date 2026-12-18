import tailwindcss from '@tailwindcss/vite';
import react from '@vitejs/plugin-react';
import fs from 'fs';
import path from 'path';
import {defineConfig} from 'vite';

const rootDir = import.meta.dirname;

export default defineConfig(() => {
  return {
    plugins: [
      react(),
      tailwindcss(),
      // Copies src/assets into dist/ so root-relative URLs like
      // "/src/assets/images/..." (e.g. generate_image output) still resolve
      // in production builds. Do not remove.
      {
        name: 'copy-unbundled-src-assets',
        apply: 'build',
        closeBundle(error?: Error): void {
          if (error) {
            return;
          }
          const distDir = path.resolve(rootDir, 'dist');
          const srcAssets = path.resolve(rootDir, 'src/assets');
          const distAssets = path.resolve(distDir, 'src/assets');
          if (fs.existsSync(distDir) && fs.existsSync(srcAssets)) {
            fs.cpSync(srcAssets, distAssets, {recursive: true, force: true});
          }
        },
      },
    ],
    resolve: {
      alias: {
        '@': path.resolve(rootDir, '.'),
      },
    },
    server: {
      // E02: dev proxy to the Control Plane (cookie auth same-origin).
      // changeOrigin MUST stay false (AHQ-E02.1-R1 FIX-01): the Control Plane
      // CSRF check requires the browser Origin to equal the request Host. With
      // changeOrigin:true the proxy rewrites Host to the upstream authority
      // (127.0.0.1:18080) while the browser still sends Origin 127.0.0.1:3000,
      // so every cookie-authenticated mutation was rejected with 403 CSRF_FAILED.
      // Do not relax the Control Plane check and do not add rewriteWsOrigin.
      proxy: {
        '/api': {
          target: process.env.AHQ_CP_URL ?? 'http://127.0.0.1:18080',
          changeOrigin: false,
          ws: true,
          rewrite: (path: string) => path.replace(/^\/api/, ''),
        },
      },
      // HMR is disabled in AI Studio via DISABLE_HMR env var.
      // Do not modify—file watching is disabled to prevent flickering during agent edits.
      hmr: process.env.DISABLE_HMR !== 'true',
      // Disable file watching when DISABLE_HMR is true to save CPU during agent edits.
      watch: process.env.DISABLE_HMR === 'true' ? null : {},
    },
  };
});
