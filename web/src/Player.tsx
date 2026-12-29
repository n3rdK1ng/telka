import { TvMinimal } from 'lucide-preact'
import type { ComponentChildren } from 'preact'
import { useEffect, useRef, useState } from 'preact/hooks'
import { clock } from './format.ts'
import { type Media, received, type Track, tell, tv } from './tv.ts'
import { Button, IconButton, Mark, Swap } from './ui.tsx'

/** What is playing: in telka's own player, if that is open, or in another app. */
type Playing = Media & { own?: boolean; tracks?: Track[] }

function whatPlays(): Playing | null {
  const { player, media, now = 0 } = tv.value ?? {}
  if (!player) return media ?? null
  return {
    ...player,
    own: true,
    package: '',
    app: 'telka',
    artist: '',
    updated: now,
    speed: player.playing && !player.loading ? 1 : 0,
    canSeek: true,
    canNext: false,
    canPrevious: false,
  }
}

const control = (action: string, more: object = {}) =>
  tell(tv.value?.player ? 'player' : 'media', { action, ...more })

/** Its height is the same whether or not something plays. */
export function Player() {
  const cover = useCover(whatPlays())
  if (!tv.value) return null
  const { foreground, mediaAccess, sounding, system } = tv.value
  const media = whatPlays()
  // Without access to sessions, media keys still work and Android tells whether there is sound.
  const byKey = !media && !foreground && system.status === 'ready'
  const blind = !media && (byKey || !mediaAccess)
  const playing = media ? media.playing : blind && sounding
  // The app on screen is named below already.
  const onScreen = media && (media.own ? foreground : !foreground && media.package === system.app)

  let title = playing ? 'Something is playing' : 'Nothing is playing'
  let artist = 'Start something from Apps'
  if (media) [title, artist] = [media.title || media.app, media.artist]
  else if (byKey) artist = 'The buttons go to the app on screen'
  else if (blind) artist = 'Play, pause and skip still work'

  const usable = blind || Boolean(media)
  return (
    <section
      aria-label="Now playing"
      className="relative isolate overflow-hidden rounded-2xl border border-line p-4 [grid-area:playing]"
    >
      <Glow url={cover.url} />
      <div className="flex items-center gap-3.5">
        <Art own={media?.own} cover={cover} />
        <div className="min-w-0 flex-1 *:min-h-[1.45em] *:truncate">
          <p className="text-base font-semibold tracking-[-0.02em]">{title}</p>
          <p className="text-sm text-muted">{artist}</p>
        </div>
      </div>

      <Scrubber media={media} playing={playing} app={media && !onScreen ? media.app : ''} />

      {/* Rewind and fast-forward appear for apps that do not say what they play. */}
      <div
        className={
          byKey
            ? '-mx-3 mt-1.5 grid grid-cols-[repeat(3,1fr)_52px_repeat(3,1fr)] items-center justify-items-center'
            : 'mt-1.5 grid grid-cols-[1fr_44px_52px_44px_1fr] items-center justify-items-center gap-3 *:first:-ml-3'
        }
      >
        <MediaButton action="stop" label="Stop" enabled={usable} className="justify-self-start text-muted">
          <rect x="6" y="6" width="12" height="12" rx="1.5" />
        </MediaButton>
        {byKey && (
          <MediaButton action="rewind" label="Rewind" enabled className="-scale-x-100">
            <TwoTriangles />
          </MediaButton>
        )}
        <MediaButton
          action="previous"
          label="Previous"
          enabled={media?.canPrevious ?? blind}
          className="-scale-x-100"
        >
          <ToTheEnd />
        </MediaButton>
        <button
          type="button"
          aria-label="Play or pause"
          disabled={!usable}
          onClick={() => control('toggle')}
          className="shrinks grid size-13 place-items-center rounded-full bg-text text-bg disabled:bg-line disabled:text-faint disabled:opacity-100"
        >
          <Filled className={`fades ${playing ? 'scale-90 opacity-0' : ''}`}>
            <path d="M7 4.8v14.4a.8.8 0 0 0 1.22.68l11.6-7.2a.8.8 0 0 0 0-1.36L8.22 4.12A.8.8 0 0 0 7 4.8z" />
          </Filled>
          <Filled className={`fades ${playing ? '' : 'scale-90 opacity-0'}`}>
            <rect x="6" y="4.5" width="4.2" height="15" rx="1" />
            <rect x="13.8" y="4.5" width="4.2" height="15" rx="1" />
          </Filled>
        </button>
        <MediaButton action="next" label="Next" enabled={media?.canNext ?? blind}>
          <ToTheEnd />
        </MediaButton>
        {byKey && (
          <MediaButton action="forward" label="Fast-forward" enabled>
            <TwoTriangles />
          </MediaButton>
        )}
      </div>

      <Tracks tracks={media?.tracks ?? []} />
    </section>
  )
}

const Filled = ({ children, className = '' }: { children: ComponentChildren; className?: string }) => (
  <svg viewBox="0 0 24 24" className={`size-5 fill-current [grid-area:1/1] ${className}`} aria-hidden="true">
    {children}
  </svg>
)
const ToTheEnd = () => (
  <>
    <path d="M5 5.7v12.6a.7.7 0 0 0 1.08.59L16 12.59a.7.7 0 0 0 0-1.18L6.08 5.11A.7.7 0 0 0 5 5.7z" />
    <rect x="17" y="5" width="2.4" height="14" rx=".8" />
  </>
)
const TwoTriangles = () => (
  <path d="M12.5 6.2v11.6a.7.7 0 0 0 1.1.57l8-5.8a.7.7 0 0 0 0-1.14l-8-5.8a.7.7 0 0 0-1.1.57zM2.5 6.2v11.6a.7.7 0 0 0 1.1.57l8-5.8a.7.7 0 0 0 0-1.14l-8-5.8a.7.7 0 0 0-1.1.57z" />
)

interface MediaButtonProps {
  action: string
  label: string
  enabled: boolean
  className?: string
  children: ComponentChildren
}

const MediaButton = ({ action, label, enabled, className = '', children }: MediaButtonProps) => (
  <IconButton
    aria-label={label}
    disabled={!enabled}
    onClick={() => control(action)}
    className={`max-w-full ${className}`}
  >
    <Filled>{children}</Filled>
  </IconButton>
)

function Scrubber({ media, playing, app }: { media: Playing | null; playing: boolean; app: string }) {
  const [, tick] = useState(0)
  /** Where the finger is, from 0 to 1, or was until just now. */
  const [chosen, choose] = useState<number>()
  const settling = useRef<Timer>(undefined)
  useEffect(() => {
    const timer = setInterval(() => document.hidden || tick((count) => count + 1), 500)
    return () => clearInterval(timer)
  }, [])

  const duration = media?.duration ?? 0
  let position = 0
  if (media && chosen !== undefined) position = chosen * duration
  else if (media) {
    const age = (media.updated && (tv.value?.now ?? 0) - media.updated) + performance.now() - received.value
    position = Math.min(Math.max(0, media.position + age * media.speed), duration || Number.POSITIVE_INFINITY)
  }
  const part = duration ? position / duration : 0

  function seek(to: number) {
    control('seek', { position: Math.round(to * duration) })
    // Stays where the finger left it until the app reports the new position.
    settling.current = setTimeout(() => choose(undefined), 700)
  }
  return (
    <div className="relative mt-2.5 h-10 text-xs leading-none text-muted tabular-nums">
      <div className="absolute inset-x-0 top-2.5 h-1 overflow-hidden rounded-full bg-line">
        <div
          className={`h-full origin-left ${playing ? 'bg-text' : 'bg-muted'}`}
          style={{ transform: `scaleX(${part})` }}
        />
      </div>
      <input
        type="range"
        aria-label="Position"
        min={0}
        max={1000}
        value={Math.round(part * 1000)}
        disabled={!media?.canSeek || !duration}
        onInput={(event) => {
          clearTimeout(settling.current)
          choose(event.currentTarget.valueAsNumber / 1000)
        }}
        onChange={(event) => seek(event.currentTarget.valueAsNumber / 1000)}
      />
      <time className="absolute bottom-0 left-0">{media && clock(position)}</time>
      <span className="absolute inset-x-18 bottom-0 truncate text-center leading-tight text-faint">
        {app}
      </span>
      <time className="absolute right-0 bottom-0">{duration > 0 && clock(duration)}</time>
    </div>
  )
}

/** The colours of what plays, behind the whole card. A blurred copy needs no access to the picture's pixels. */
const Glow = ({ url }: { url: string }) => (
  <div aria-hidden="true" className="absolute -inset-8 -z-1 grid opacity-25 blur-2xl saturate-150">
    <Swap
      id={url}
      enter="animate-fade-in"
      leave="animate-fade-out"
      className="size-full [animation-duration:800ms]"
    >
      {url && <img src={url} alt="" referrerpolicy="no-referrer" className="size-full object-cover" />}
    </Swap>
  </div>
)

interface Cover {
  url: string
  className: string
}

/** The first picture that loads, then the icon of the app, then nothing. */
function useCover(media: Playing | null): Cover {
  const [cover, setCover] = useState({ url: '', className: '' })
  const covers = media?.art ?? []
  const icon = media?.package && `/api/apps/icon?package=${encodeURIComponent(media.package)}`
  const candidates = [...covers, icon].filter(Boolean).join(' ')

  useEffect(() => {
    let current = true
    async function pick() {
      for (const url of candidates.split(' ').filter(Boolean)) {
        const image = Object.assign(new Image(), { referrerPolicy: 'no-referrer', src: url })
        // The phone may have no way to the internet.
        const patience = new Promise((give) => setTimeout(give, 5000, false))
        const loaded = await Promise.race([
          image.decode().then(
            () => true,
            () => false,
          ),
          patience,
        ])
        // Something else plays by now.
        if (!current) return
        if (loaded) return setCover({ url, className: fit(image) })
      }
      setCover({ url: '', className: '' })
    }
    pick()
    return () => {
      current = false
    }
  }, [candidates])
  return cover
}

function Art({ own, cover }: { own?: boolean; cover: Cover }) {
  return (
    <div
      aria-hidden="true"
      className="framed grid size-13 flex-none place-items-center overflow-hidden rounded-lg bg-raised text-faint"
    >
      {/* telka's own player has no picture, but telka has a sign. */}
      <div className="[grid-area:1/1]">{own ? <Mark className="size-5" /> : <TvMinimal />}</div>
      <Swap
        id={cover.url}
        enter="animate-fade-in"
        leave={cover.url ? 'animate-stay' : 'animate-fade-out'}
        className="size-full"
      >
        {cover.url && (
          <div className="grid size-full place-items-center bg-raised">
            <img src={cover.url} alt="" referrerpolicy="no-referrer" className={cover.className} />
          </div>
        )}
      </Swap>
    </div>
  )
}

function fit(image: HTMLImageElement) {
  if (image.src.includes('/api/apps/icon')) return 'max-h-8 max-w-10 rounded-sm'
  // YouTube adds black bars to some pictures.
  const barred =
    /^https?:\/\/[^/]*\.ytimg\.com\//.test(image.src) && image.naturalWidth < image.naturalHeight * 1.5
  return `size-full object-cover ${barred ? 'scale-[1.34]' : ''}`
}

function Tracks({ tracks }: { tracks: Track[] }) {
  if (!tracks.length) return null
  const kinds = { audio: 'Audio', subtitle: 'Subtitles' }
  return (
    <div className="mt-3.5 grid gap-2.5 border-t border-line pt-3.5">
      {Object.entries(kinds).map(([kind, name]) => {
        const found = tracks.filter((track) => track.kind === kind)
        if (!found.length) return null
        return (
          <div key={kind} className="flex flex-wrap items-center gap-1.5">
            <span className="w-18 text-[13px] text-muted">{name}</span>
            {found.map((track) => (
              <Button
                key={track.id}
                aria-pressed={track.selected}
                disabled={!track.supported}
                onClick={() => control('track', { id: track.id })}
              >
                {track.name}
              </Button>
            ))}
          </div>
        )
      })}
    </div>
  )
}
