import { cpSync, existsSync, mkdirSync, readdirSync, readFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vite';

const here = dirname(fileURLToPath(import.meta.url));
const threeDir = resolve(here, 'node_modules/three');

// Three.js is also served at /lib for the apps the AI writes
// (they run in sandboxed iframes and load it through an import map).
function threeLib() {
  return {
    name: 'akari-three-lib',
    configureServer(server) {
      server.middlewares.use('/lib', (req, res, next) => {
        const rel = decodeURIComponent((req.url || '/').split('?')[0]);
        const file = rel.startsWith('/addons/')
          ? join(threeDir, 'examples/jsm', rel.slice('/addons/'.length))
          : join(threeDir, 'build', rel);
        if (!file.startsWith(threeDir) || !existsSync(file)) return next();
        res.setHeader('Content-Type', 'text/javascript');
        res.setHeader('Access-Control-Allow-Origin', '*');
        res.end(readFileSync(file));
      });
    },
    closeBundle() {
      const out = resolve(here, 'dist/lib');
      mkdirSync(out, { recursive: true });
      for (const f of readdirSync(join(threeDir, 'build'))) {
        if (f.endsWith('.js')) cpSync(join(threeDir, 'build', f), join(out, f));
      }
      cpSync(join(threeDir, 'examples/jsm'), join(out, 'addons'), { recursive: true });
      cpSync(join(threeDir, 'LICENSE'), join(out, 'THREE-LICENSE.txt'));
    },
  };
}


export default defineConfig({
  base: '/',
  plugins: [threeLib()],
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    target: 'es2022',
    chunkSizeWarningLimit: 1500,
  },
  server: {
    port: 5173,
    proxy: {
      '/api': { target: 'http://127.0.0.1:7860', ws: true },
    },
  },
});
