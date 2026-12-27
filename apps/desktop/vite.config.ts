import react from '@vitejs/plugin-react';
import { defineConfig } from 'vitest/config';

// En développement « web », l'interface parle au vrai moteur servi par `opendeck-cli serve`.
const backend = process.env.OPENDECK_API ?? 'http://127.0.0.1:1421';

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    host: '127.0.0.1',
    port: 1420,
    strictPort: true,
    proxy: { '/api': { target: backend, ws: true } },
  },
  build: {
    target: ['es2022', 'chrome105', 'safari16'],
    sourcemap: false,
    chunkSizeWarningLimit: 900,
  },
  test: { include: ['src/**/*.test.ts'], setupFiles: ['src/test/setup.ts'] },
});
