import { fileURLToPath, URL } from 'node:url'
import { build } from 'vite'
import react from '@vitejs/plugin-react'

await build({
  root: process.cwd(),
  configFile: false,
  logLevel: 'info',
  plugins: [react()],
  resolve: {
    alias: {
      '@': fileURLToPath(new URL('./src', import.meta.url))
    }
  },
  envPrefix: ['VITE_', 'TAURI_'],
  build: {
    target: 'chrome105',
    outDir: 'dist',
    assetsDir: 'assets',
    chunkSizeWarningLimit: 1500
  }
})
