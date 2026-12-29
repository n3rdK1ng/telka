import { signal } from '@preact/signals'

/** What the TV tells every paired phone whenever something changes. The server is src/remote/mod.rs. */
export interface Tv {
  power: 'on' | 'asleep'
  /** Whether telka itself is on screen. */
  foreground: boolean
  /** These numbers change with the lists behind /api/apps and /api/inputs. */
  apps: number
  inputs: number
  /** Whether telka may open apps while another one is on screen. */
  mayStart: boolean
  /** Whether telka may see what is playing. */
  mediaAccess: boolean
  lowRam: boolean
  /** Whether there is any sound. */
  sounding: boolean
  /** The TV's clock, to which `media.updated` refers. */
  now: number
  volume: { level: number; max: number; muted: boolean; fixed: boolean }
  /** The TV's own remote service, which telka uses to control other apps. */
  system: {
    status: 'unpaired' | 'connecting' | 'ready' | 'unavailable' | 'refused'
    /** The app on screen, if it is known. */
    app: string
    /** The text field that has the focus on the TV. */
    field: { label: string } | null
    missing_relay: string | null
  }
  /** The app that Android says is playing. */
  media: Media | null
  /** telka's own player, if it is open. */
  player: Player | null
}

export interface Media {
  package: string
  app: string
  title: string
  artist: string
  /** Pictures to try, the best one first. */
  art?: string[]
  playing: boolean
  position: number
  duration: number
  updated: number
  speed: number
  canSeek: boolean
  canNext: boolean
  canPrevious: boolean
}

export interface Player {
  title: string
  playing: boolean
  loading: boolean
  position: number
  duration: number
  tracks: Track[]
}

export interface Track {
  id: string
  kind: 'audio' | 'subtitle'
  name: string
  selected: boolean
  supported: boolean
}

export interface App {
  package: string
  title: string
  hidden: boolean
  pinned: boolean
  /** The config file puts it on the home screen, so it cannot be hidden. */
  home: boolean
}

export interface Input {
  id: string
  label: string
  state: 'connected' | 'standby' | 'disconnected'
  /** The socket of a device that told the TV its name. */
  parent?: string
}

// Components that read `.value` of these are drawn again when it changes.

export const tv = signal<Tv | null>(null)
/** When `tv` arrived, by the clock of the phone. */
export const received = signal(0)
export const offline = signal(false)
export const paired = signal(true)
export const message = signal({ text: '', shown: false })

let messageTimer: Timer
export function toast(text: string) {
  message.value = { text, shown: true }
  clearTimeout(messageTimer)
  messageTimer = setTimeout(() => {
    message.value = { text, shown: false }
  }, 4000)
}

// Asking the TV

export class Refusal extends Error {
  constructor(
    text: string,
    readonly status = 0,
  ) {
    super(text)
  }
}

/** Sends `body` if there is one, otherwise only asks. */
export async function request<T = unknown>(path: string, body?: object, patience = 10_000): Promise<T> {
  let response: Response
  try {
    response = await fetch(`/api/${path}`, {
      method: body ? 'POST' : 'GET',
      body: body && JSON.stringify(body),
      signal: AbortSignal.timeout(patience),
    })
  } catch {
    throw new Refusal('The TV does not answer. Is it on, and on the same network?')
  }
  const answer = await response.json()
  if (response.status === 401) paired.value = false
  if (!response.ok) throw new Refusal(answer.error, response.status)
  return answer
}

/** For taps: failures show as a toast. Resolves to whether it worked. */
export async function tell(path: string, body: object = {}) {
  try {
    await request(path, body)
    return true
  } catch (error) {
    if (error instanceof Refusal && error.status !== 401) toast(error.message)
    return false
  }
}

let sending: Promise<unknown> = Promise.resolve()
let waiting = 0

/** Like `tell`, but in order. While a button is held, steps the TV cannot keep up with are dropped. */
export function enqueue(path: string, body: object, droppable = false) {
  if (droppable && waiting > 2) return
  waiting++
  sending = sending.then(() => tell(path, body)).finally(() => waiting--)
}

// Listening to the TV, over one connection that is closed while the page is not visible

let events: EventSource | undefined
/** When the TV was last heard of. */
let heard = 0

function connect() {
  if (events || document.hidden || !paired.value) return
  heard = performance.now()
  events = new EventSource('/api/events')
  events.addEventListener('alive', () => {
    heard = performance.now()
  })
  events.onmessage = ({ data }) => {
    heard = received.value = performance.now()
    tv.value = JSON.parse(data)
    offline.value = false
  }
  events.onerror = () => {
    offline.value = true
    // The browser retries by itself unless the TV refused.
    if (events?.readyState !== EventSource.CLOSED) return
    disconnect()
    request('state')
      .catch(() => {})
      .finally(() => setTimeout(connect, 3000))
  }
}

function disconnect() {
  events?.close()
  events = undefined
}

export function listen() {
  paired.subscribe((yes) => (yes ? connect() : disconnect()))
  document.addEventListener('visibilitychange', () => (document.hidden ? disconnect() : connect()))
  // A TV that falls asleep may leave the connection open but silent, and the browser would wait forever.
  // The TV says something every 20 seconds.
  setInterval(() => {
    if (!events || performance.now() - heard < 50_000) return
    offline.value = true
    disconnect()
    connect()
  }, 5000)
}
