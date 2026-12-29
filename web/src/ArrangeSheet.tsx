import { ChevronDown, ChevronUp, Eye, EyeOff, Pin } from 'lucide-preact'
import type { TargetedMouseEvent } from 'preact'
import { useLayoutEffect, useRef, useState } from 'preact/hooks'
import { apps, loadApps } from './Apps.tsx'
import { moved } from './format.ts'
import { type App, tell } from './tv.ts'
import { Button, IconButton, Sheet } from './ui.tsx'

/** Applies a change at once and lets the TV confirm it. */
async function change(path: string, body: object, next: App[]) {
  // The order of the server: pinned ones, then by name, which the server knows best.
  apps.value = [...next.filter((app) => app.pinned), ...next.filter((app) => !app.pinned)]
  if (!(await tell(path, body))) loadApps().catch(() => {})
}

const pinned = () => apps.value.filter((app) => app.pinned).map((app) => app.package)

function pin(packages: string[]) {
  const place = (app: App) => packages.indexOf(app.package) + 1 || 999
  const next = apps.value.map((app) => ({ ...app, pinned: packages.includes(app.package) }))
  change(
    'apps/pin',
    { pinned: packages },
    next.sort((a, b) => place(a) - place(b)),
  )
}

function hide(name: string, hidden: boolean) {
  const next = apps.value.map((app) =>
    app.package === name ? { ...app, hidden, pinned: app.pinned && !hidden } : app,
  )
  change('apps/hide', { package: name, hidden }, next)
}

export function ArrangeSheet() {
  const sheet = useRef<HTMLDialogElement>(null)
  const [open, setOpen] = useState(false)
  return (
    <>
      <Button
        onClick={() => {
          setOpen(true)
          sheet.current?.showModal()
        }}
      >
        Arrange
      </Button>
      <Sheet sheet={sheet} title="Arrange apps" onClose={() => setOpen(false)}>
        {open && <Rows />}
      </Sheet>
    </>
  )
}

function Rows() {
  const list = useRef<HTMLUListElement>(null)
  useSliding(list)
  const count = pinned().length
  const ordered = [...apps.value.filter((app) => !app.hidden), ...apps.value.filter((app) => app.hidden)]
  return (
    <ul
      ref={list}
      className="overflow-y-auto overscroll-contain pt-1 pr-2.5 pb-[calc(16px+env(safe-area-inset-bottom))] pl-5"
    >
      {ordered.map((app, index) => (
        <Row key={app.package} app={app} first={index === 0} last={index === count - 1} />
      ))}
    </ul>
  )
}

function Row({ app, first, last }: { app: App; first: boolean; last: boolean }) {
  /** A row that moves loses the focus, which would throw people with a keyboard back to the start. */
  const act = (action: () => void) => (event: TargetedMouseEvent<HTMLButtonElement>) => {
    const button = event.currentTarget
    action()
    requestAnimationFrame(() => button.focus({ preventScroll: true }))
  }
  const move = (by: number) => act(() => pin(moved(pinned(), app.package, by)))
  const togglePin = act(() =>
    pin(app.pinned ? pinned().filter((name) => name !== app.package) : [...pinned(), app.package]),
  )
  return (
    <li className="flex h-13 items-center text-faint">
      <span className={`min-w-0 flex-1 truncate text-[15px] ${app.hidden ? '' : 'text-text'}`}>
        {app.title}
      </span>
      {app.pinned && (
        <>
          <IconButton aria-label={`Move up ${app.title}`} disabled={first} onClick={move(-1)}>
            <ChevronUp />
          </IconButton>
          <IconButton aria-label={`Move down ${app.title}`} disabled={last} onClick={move(1)}>
            <ChevronDown />
          </IconButton>
        </>
      )}
      {!app.hidden && !app.home && (
        <IconButton
          aria-label={`Pin ${app.title}`}
          aria-pressed={app.pinned}
          onClick={togglePin}
          className="aria-pressed:text-text aria-pressed:*:fill-current"
        >
          <Pin />
        </IconButton>
      )}
      {/* The config file decides about the home screen. */}
      {app.home ? (
        <small className="px-2.5 text-[13px]">Home screen</small>
      ) : (
        <IconButton
          aria-label={`${app.hidden ? 'Show' : 'Hide'} ${app.title}`}
          onClick={act(() => hide(app.package, !app.hidden))}
          className={app.hidden ? 'text-text' : ''}
        >
          {app.hidden ? <EyeOff /> : <Eye />}
        </IconButton>
      )}
    </li>
  )
}

/** Rows slide from where they were, so that it is clear which one went where. */
function useSliding(list: { current: HTMLUListElement | null }) {
  const before = useRef(new Map<Element, number>())
  useLayoutEffect(() => {
    const calm = matchMedia('(prefers-reduced-motion: reduce)').matches
    const now = new Map<Element, number>()
    for (const row of (list.current?.children ?? []) as Iterable<HTMLElement>) {
      const top = row.offsetTop
      const distance = (before.current.get(row) ?? top) - top
      now.set(row, top)
      if (!distance || calm) continue
      const frames = [{ transform: `translateY(${distance}px)` }, { transform: 'none' }]
      row.animate(frames, { duration: 200, easing: 'cubic-bezier(0.23, 1, 0.32, 1)' })
    }
    before.current = now
  })
}
