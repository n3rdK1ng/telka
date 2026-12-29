import tailwindcss from '@tailwindcss/vite'
import { defineConfig, type ProxyOptions } from 'vite'
import { pretendTv } from './dev/tv.ts'

// `bun dev` talks to a pretend TV, `TV=http://192.168.0.50:8080 bun dev` to a real one.
const tv = process.env.TV

/** The TV refuses requests from other pages. Ones from this page have to look like its own, and only those. */
const passOwnRequests: ProxyOptions['configure'] = (proxy) => {
  proxy.on('proxyReq', (toTv, { headers }) => {
    if (tv && headers.origin === `http://${headers.host}`) toTv.setHeader('origin', new URL(tv).origin)
  })
}

export default defineConfig({
  plugins: [tailwindcss(), !tv && pretendTv()],
  server: {
    // On the network for phones, but with a real TV only if asked: `bun dev --host`.
    host: !tv,
    proxy: tv ? { '/api': { target: tv, changeOrigin: true, configure: passOwnRequests } } : undefined,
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
