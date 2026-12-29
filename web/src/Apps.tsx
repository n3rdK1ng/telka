import { signal } from '@preact/signals'
import { Gamepad2, HdmiPort } from 'lucide-preact'
import type { HTMLAttributes } from 'preact'
import { useRef, useState } from 'preact/hooks'
import { ArrangeSheet } from './ArrangeSheet.tsx'
import { type App, type Input, request, tell, toast, tv } from './tv.ts'
import { Button, Command, fieldBox, Notice } from './ui.tsx'
import { useList } from './use-list.ts'

export const apps = signal<App[]>([])

export const inputs = signal<Input[]>([])

export async function loadApps() {
  apps.value = (await request<{ apps: App[] }>('apps')).apps
}

export const Apps = (props: HTMLAttributes<HTMLDivElement>) => (
  <div {...props} className="fades grid gap-7 pb-6 data-asleep:pt-7 data-asleep:opacity-30">
    <Link />
    {tv.value?.mayStart === false && (
      <Notice>
        Android blocks opening apps while another one is on screen. Allow it once from a computer:
        <Command>adb shell appops set dev.telka SYSTEM_ALERT_WINDOW allow</Command>
      </Notice>
    )}
    <Inputs />
    <section>
      <div className="mb-3 flex items-center justify-between">
        <h2>Apps</h2>
        <ArrangeSheet />
      </div>
      {/* Without the minimum of 0, one long name would widen its whole column. */}
      <ul className="grid grid-cols-3 gap-x-3 gap-y-4 sideways:grid-cols-[repeat(auto-fill,minmax(104px,1fr))]">
        {apps.value
          .filter((app) => !app.hidden)
          .map((app) => (
            <li key={app.package}>
              <Tile app={app} />
            </li>
          ))}
      </ul>
    </section>
  </div>
)

export const launch = async (app: App) =>
  (await tell('apps/launch', { package: app.package })) && toast(`Opening ${app.title}`)

export const switchTo = async (input: Input) =>
  (await tell('inputs/switch', { id: input.id })) && toast(`Switching to ${input.label}`)

export const isConsole = (input: Input) => /playstation|ps\d|xbox|switch|nintendo/i.test(input.label)

const Tile = ({ app }: { app: App }) => (
  <button type="button" className="shrinks block w-full text-left" onClick={() => launch(app)}>
    <AppPicture app={app} className="rounded-[10px]" lazy />
    <span className="mt-[7px] block truncate text-xs text-muted">{app.title}</span>
  </button>
)

interface PictureProps {
  app: Pick<App, 'package' | 'title'>
  className: string
  lazy?: boolean
}

/** The banner or the icon of an app, or the first letter of its name if it has none. */
export function AppPicture({ app, className, lazy }: PictureProps) {
  const [kind, setKind] = useState<'' | 'icon' | 'banner' | 'none'>('')
  return (
    <span
      aria-hidden="true"
      className={`framed grid aspect-video place-items-center overflow-hidden bg-raised ${className}`}
    >
      {kind === 'none' ? (
        <span className="text-[15px] font-semibold text-muted">{[...app.title][0]?.toUpperCase()}</span>
      ) : (
        <img
          src={`/api/apps/icon?package=${encodeURIComponent(app.package)}`}
          alt=""
          loading={lazy ? 'lazy' : 'eager'}
          onLoad={({ currentTarget: image }) =>
            setKind(image.naturalWidth > image.naturalHeight ? 'banner' : 'icon')
          }
          onError={() => setKind('none')}
          className={`absolute transition-opacity ${kind ? '' : 'opacity-0'} ${
            kind === 'banner' ? 'size-full object-cover' : 'inset-1/5 size-3/5 object-contain'
          }`}
        />
      )}
    </span>
  )
}

function Link() {
  const input = useRef<HTMLInputElement>(null)
  async function open() {
    const field = input.current
    const url = field?.value.trim()
    if (!field || !url) return field?.focus()
    if (!(await tell('open', { url }))) return
    field.value = ''
    field.blur()
    toast('Opening it on the TV')
  }
  return (
    <form
      onSubmit={(event) => {
        event.preventDefault()
        open()
      }}
    >
      <label>
        <h2>Open a link</h2>
        <div className={fieldBox}>
          <input
            ref={input}
            type="text"
            inputMode="url"
            placeholder="YouTube or Twitch link"
            autoComplete="off"
            autoCapitalize="off"
            spellcheck={false}
            enterkeyhint="go"
          />
          <Button primary type="submit" className="min-h-10">
            Open
          </Button>
        </div>
      </label>
    </form>
  )
}

const STATES = { standby: 'in standby', connected: 'connected', disconnected: 'not connected' }

function Inputs() {
  useList(tv.value?.inputs, async () => {
    inputs.value = (await request<{ inputs: Input[] }>('inputs')).inputs
  })
  if (!inputs.value.length) return null

  // Devices that told the TV their name come first: they are what people look for.
  const devices = inputs.value.filter((input) => input.parent)
  const sockets = inputs.value.filter((input) => !input.parent)
  const socketOf = (device: Input) => sockets.find((socket) => socket.id === device.parent)?.label
  // No input is left alone in a row.
  const columns = { 1: 'grid-cols-1', 2: 'grid-cols-2', 4: 'grid-cols-2' }[sockets.length] ?? 'grid-cols-3'
  return (
    <section>
      <h2>Inputs</h2>
      <ul className={`mt-3 grid gap-2 ${columns}`}>
        {devices.map((device) => (
          <li key={device.id} className="col-span-full">
            <InputButton input={device} className="h-16 border-line-strong px-3.5">
              {isConsole(device) ? <Gamepad2 /> : <HdmiPort />}
              <span className="min-w-0 truncate text-[15px] leading-[1.3]">
                {device.label}
                <small className="block text-xs font-normal text-muted">
                  {[socketOf(device), STATES[device.state]].filter(Boolean).join(', ')}
                </small>
              </span>
            </InputButton>
          </li>
        ))}
        {sockets.map((socket) => (
          <li key={socket.id}>
            <InputButton input={socket} className="h-14 justify-center border-line px-1.5">
              <span className="truncate">{socket.label}</span>
            </InputButton>
          </li>
        ))}
      </ul>
    </section>
  )
}

const InputButton = ({
  input,
  className,
  children,
}: {
  input: Input
  className: string
  children: preact.ComponentChildren
}) => (
  <button
    type="button"
    onClick={() => switchTo(input)}
    className={`shrinks flex w-full items-center gap-3 rounded-xl border text-left text-sm font-medium hover:bg-raised active:bg-raised ${
      input.state === 'disconnected' ? 'text-faint' : ''
    } ${className}`}
  >
    {children}
  </button>
)
