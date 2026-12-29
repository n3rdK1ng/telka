import tailwindcss from '@tailwindcss/vite'
import { defineConfig } from 'vite'
import { pretendTv } from './dev/tv.ts'

// `bun dev` talks to a pretend TV, `TV=http://192.168.0.50:8080 bun dev` to a real one.
const tv = process.env.TV

export default defineConfig({
  plugins: [tailwindcss(), !tv && pretendTv()],
  server: {
    host: true,
    // The TV refuses requests that come from another page, so they have to look like its own.
    proxy: tv ? { '/api': { target: tv, changeOrigin: true, headers: { origin: tv } } } : undefined,
  },
  build: {
    // The names are fixed, because src/remote/mod.rs builds these files into telka.
    assetsInlineLimit: 0,
    modulePreload: false,
    rolldownOptions: {
      output: {
        entryFileNames: 'app.js',
        assetFileNames: ({ names }) => names[0]?.replace('index', 'app') ?? '[name][extname]',
      },
    },
  },
})
