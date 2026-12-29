import type { IncomingMessage, ServerResponse } from 'node:http'
import type { Plugin } from 'vite'
import type { App, Input, Tv } from '../src/tv.ts'

/**
 * A pretend TV, so that the page can be worked on without a real one. The pairing code is 123456 and the
 * code for other apps ABC123. `/?tv=asleep,unpaired` starts in another state; SCENES lists them all.
 */

const minutes = (count: number) => count * 60_000

const app = (packageName: string, title: string, more: Partial<App> = {}): App => ({
  package: packageName,
  title,
  hidden: false,
  pinned: false,
  home: false,
  ...more,
})

const APPS: App[] = [
  app('spotify', 'Spotify', { pinned: true, home: true }),
  app('smarttube', 'SmartTube', { pinned: true }),
  app('twitch', 'Twitch', { pinned: true }),
  app('kick', 'Kick'),
  app('max', 'HBO Max'),
  app('media', 'Přehrávač médií z úložiště USB'),
  app('netflix', 'Netflix'),
  app('store', 'Play Store', { hidden: true }),
]

const start = (): Tv => ({
  power: 'on',
  foreground: false,
  apps: 1,
  inputs: 1,
  mayStart: true,
  mediaAccess: true,
  lowRam: false,
  sounding: true,
  now: Date.now(),
  volume: { level: 14, max: 100, muted: false, fixed: false },
  system: { status: 'ready', app: 'spotify', field: null, missing_relay: null },
  media: {
    package: 'spotify',
    app: 'Spotify',
    title: 'Weird Fishes / Arpeggi',
    artist: 'Radiohead',
    art: ['/api/media/art'],
    playing: true,
    position: minutes(1.5),
    duration: minutes(5.3),
    updated: Date.now(),
    speed: 1,
    canSeek: true,
    canNext: true,
    canPrevious: true,
  },
  player: null,
})

const SCENES: Record<string, (tv: Tv) => void> = {
  asleep: (tv) => {
    tv.power = 'asleep'
  },
  home: (tv) => {
    tv.foreground = true
    tv.media = null
    tv.sounding = false
  },
  silent: (tv) => {
    tv.media = null
  },
  youtube: (tv) => {
    tv.system.app = 'smarttube'
    tv.system.field = { label: 'Search' }
    if (tv.media)
      Object.assign(tv.media, {
        package: 'smarttube',
        app: 'SmartTube',
        title: 'Calin – Pistácie',
        artist: 'Calin',
        art: [],
      })
  },
  unknown: (tv) => {
    tv.system.app = 'com.example'
  },
  unpaired: (tv) => {
    tv.system.status = 'unpaired'
  },
  relay: (tv) => {
    Object.assign(tv.system, { status: 'unavailable', missing_relay: '192.168.0.2:6466' })
  },
  blind: (tv) => {
    Object.assign(tv, { mediaAccess: false, mayStart: false, media: null })
  },
  film: (tv) => {
    tv.foreground = true
    tv.player = {
      title: 'The Long Winter',
      playing: true,
      loading: false,
      position: minutes(42),
      duration: minutes(118),
      tracks: [
        { id: 'a1', kind: 'audio', name: 'Czech', selected: true, supported: true },
        { id: 'a2', kind: 'audio', name: 'English', selected: false, supported: true },
        { id: 's1', kind: 'subtitle', name: 'English', selected: true, supported: true },
      ],
    }
  },
}

const picture = (width: number, height: number, inside: string) =>
  `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}">${inside}</svg>`

const COVER = picture(
  320,
  320,
  '<defs><linearGradient id="g" x2="1" y2="1"><stop stop-color="#5b5bd6"/><stop offset="1" stop-color="#e5866b"/></linearGradient></defs><path fill="url(#g)" d="M0 0h320v320H0z"/><circle cx="160" cy="160" r="70" fill="#f6d9a8"/>',
)

/** Some apps have a wide banner, some a square icon, and some nothing. */
const ICONS: Record<string, string> = {
  spotify: picture(
    320,
    180,
    '<path fill="#1db954" d="M0 0h320v180H0z"/><text x="160" y="106" font="700 48px sans-serif" font-family="sans-serif" font-weight="700" font-size="48" fill="#fff" text-anchor="middle">Spotify</text>',
  ),
  smarttube: picture(
    96,
    96,
    '<rect width="96" height="96" rx="20" fill="#e5484d"/><path fill="#fff" d="m38 30 32 18-32 18z"/>',
  ),
  max: picture(
    320,
    180,
    '<path fill="#0a2cff" d="M0 0h320v180H0z"/><text x="160" y="106" font-family="sans-serif" font-weight="700" font-size="48" fill="#fff" text-anchor="middle">max</text>',
  ),
}

export function pretendTv(): Plugin {
  let tv = start()
  let paired = true
  let apps = APPS
  const inputs: Input[] = [
    { id: 'HW5', label: 'HDMI 1', state: 'connected' },
    { id: 'HW6', label: 'HDMI 2', state: 'disconnected' },
    { id: 'HW7', label: 'HDMI 3', state: 'disconnected' },
    { id: 'PS5', label: 'PlayStation 5', state: 'standby', parent: 'HW5' },
  ]
  const phones = new Set<ServerResponse>()

  const tell = (phone: ServerResponse) =>
    phone.write(`data: ${JSON.stringify({ ...tv, now: Date.now() })}\n\n`)
  const changed = () => phones.forEach(tell)

  // biome-ignore lint/suspicious/noExplicitAny: every request has its own body.
  const actions: Record<string, (body: any) => object | string | undefined> = {
    'pair/start': () => ({ expires: 120 }),
    pair: ({ code }) => {
      if (code !== '123456') return 'That is not the code on the TV.'
      paired = true
    },
    unpair: () => {
      paired = false
    },
    'system/pair/start': () => ({ expires: 120 }),
    'system/pair': ({ code }) => {
      if (code !== 'ABC123') return 'That is not the code on the TV.'
      tv.system.status = 'ready'
    },
    power: ({ on }) => {
      tv.power = on ? 'on' : 'asleep'
      return { state: tv.power }
    },
    key: ({ key }) => {
      if (key === 'home') tv.foreground = true
    },
    front: () => {
      tv.foreground = true
    },
    volume: ({ action }) => {
      if (action === 'mute') tv.volume.muted = !tv.volume.muted
      else tv.volume.level = Math.min(100, Math.max(0, tv.volume.level + (action === 'up' ? 1 : -1)))
    },
    media: ({ action, position }) => {
      if (!tv.media) return
      const now = Date.now()
      const reached = tv.media.position + (now - tv.media.updated) * tv.media.speed
      Object.assign(tv.media, { position: action === 'seek' ? position : reached, updated: now })
      if (action === 'toggle')
        Object.assign(tv.media, { playing: !tv.media.playing, speed: tv.media.playing ? 0 : 1 })
      if (action === 'stop') tv.media = null
    },
    player: ({ action, id, position }) => {
      if (!tv.player) return
      if (action === 'toggle') tv.player.playing = !tv.player.playing
      if (action === 'seek') tv.player.position = position
      if (action === 'stop') tv.player = null
      const kind = tv.player?.tracks.find((track) => track.id === id)?.kind
      for (const track of tv.player?.tracks ?? []) if (track.kind === kind) track.selected = track.id === id
    },
    'apps/launch': (body) => {
      Object.assign(tv, { foreground: false })
      tv.system.app = body.package
    },
    'apps/pin': ({ pinned }: { pinned: string[] }) => {
      const place = (other: App) => pinned.indexOf(other.package) + 1 || 99
      apps = apps
        .map((other) => ({ ...other, pinned: pinned.includes(other.package) }))
        .sort((a, b) => place(a) - place(b))
      tv.apps++
    },
    'apps/hide': (body) => {
      apps = apps.map((other) =>
        other.package === body.package
          ? { ...other, hidden: body.hidden, pinned: other.pinned && !body.hidden }
          : other,
      )
      tv.apps++
    },
  }

  async function answer(request: IncomingMessage, response: ServerResponse, next: () => void) {
    const { pathname, searchParams } = new URL(request.url ?? '/', 'http://tv')
    const send = (status: number, body: object) => {
      response.writeHead(status, { 'Content-Type': 'application/json' }).end(JSON.stringify(body))
    }
    const draw = (svg?: string) => {
      if (svg) response.writeHead(200, { 'Content-Type': 'image/svg+xml' }).end(svg)
      else send(404, { error: 'There is nothing here.' })
    }

    if (pathname === '/' && searchParams.has('tv')) {
      const scenes = searchParams.get('tv')?.split(',') ?? []
      tv = start()
      apps = APPS
      paired = !scenes.includes('pairing')
      for (const scene of scenes) SCENES[scene]?.(tv)
    }
    if (!pathname.startsWith('/api/')) return next()

    const path = pathname.slice(5)
    if (!paired && !['pair', 'pair/start'].includes(path))
      return send(401, { error: 'This device is not paired.' })
    if (path === 'events') {
      response.writeHead(200, { 'Content-Type': 'text/event-stream' })
      phones.add(response)
      response.on('close', () => phones.delete(response))
      return tell(response)
    }
    if (path === 'state') return send(200, tv)
    if (path === 'apps') return send(200, { apps })
    if (path === 'inputs') return send(200, { inputs })
    if (path === 'media/art') return draw(COVER)
    if (path === 'apps/icon') return draw(ICONS[searchParams.get('package') ?? ''])

    let text = ''
    for await (const part of request) text += part
    const body = JSON.parse(text || '{}')
    console.log(`TV: ${path} ${text}`)
    const result = actions[path]?.(body)
    if (typeof result === 'string') return send(409, { error: result })
    send(200, result ?? {})
    changed()
  }

  return { name: 'pretend-tv', configureServer: (server) => void server.middlewares.use(answer) }
}
