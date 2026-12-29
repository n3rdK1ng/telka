import { Ellipsis, LayoutGrid, Power } from 'lucide-preact'
import type { ComponentType } from 'preact'
import { useRef, useState } from 'preact/hooks'
import { Apps, loadApps } from './Apps.tsx'
import { Pairing } from './Pairing.tsx'
import { powerError, setPower, switching } from './power.ts'
import { Remote } from './Remote.tsx'
import { message, offline, paired, tell, tv } from './tv.ts'
import { Button, IconButton, Mark } from './ui.tsx'
import { useList } from './use-list.ts'

type Tab = 'remote' | 'apps'

export function App() {
  return (
    <>
      {paired.value ? tv.value && <Paired /> : <Pairing />}
      <Toast />
    </>
  )
}

const Toast = () => (
  <p
    role="status"
    className={`pointer-events-none fixed inset-x-0 bottom-[calc(max(var(--nav),var(--keyboard,0px))+12px)] mx-auto w-max max-w-[min(400px,calc(100vw-32px))] rounded-xl border border-line-strong bg-raised px-4 py-[11px] text-sm text-pretty transition-[opacity,translate] ${
      message.value.shown ? 'duration-220' : 'translate-y-3 opacity-0'
    }`}
  >
    {message.value.text}
  </p>
)

function Paired() {
  const [tab, setTab] = useState<Tab>('remote')
  const asleep = tv.value?.power === 'asleep'
  useList(tv.value?.apps, loadApps)

  function open(other: Tab) {
    setTab(other)
    scrollTo(0, 0)
  }
  const panel = (name: Tab) => ({
    id: name,
    role: 'tabpanel' as const,
    'aria-labelledby': `tab-${name}`,
    hidden: tab !== name,
    inert: asleep,
    'data-asleep': asleep || undefined,
  })
  return (
    <div className="mx-auto flex min-h-dvh max-w-(--width) flex-col px-(--side) pb-(--nav)">
      <Header />
      {asleep && <TurnOn />}
      <Remote {...panel('remote')} />
      <Apps {...panel('apps')} />
      <div
        role="tablist"
        className="fixed inset-x-0 bottom-0 flex h-(--nav) justify-center border-t border-line bg-bg px-(--side) pt-2 pb-[calc(8px+env(safe-area-inset-bottom))] sideways:pt-0.5 sideways:pb-[calc(2px+env(safe-area-inset-bottom))]"
      >
        <TabButton
          name="remote"
          Icon={RemoteIcon}
          label="Remote"
          selected={tab === 'remote'}
          asleep={asleep}
          open={open}
        />
        <TabButton
          name="apps"
          Icon={LayoutGrid}
          label="Apps"
          selected={tab === 'apps'}
          asleep={asleep}
          open={open}
        />
      </div>
    </div>
  )
}

interface TabProps {
  name: Tab
  Icon: ComponentType
  label: string
  selected: boolean
  asleep: boolean
  open: (tab: Tab) => void
}

/** Lucide has no remote control. */
const RemoteIcon = () => (
  <svg
    viewBox="0 0 24 24"
    className="lucide fill-none stroke-current"
    strokeLinecap="round"
    aria-hidden="true"
  >
    <rect x="7" y="3" width="10" height="18" rx="3" />
    <circle cx="12" cy="9" r="2" />
    <path d="M12 15.5h.01" strokeWidth="2.25" />
  </svg>
)

const TabButton = ({ name, Icon, label, selected, asleep, open }: TabProps) => (
  <button
    type="button"
    id={`tab-${name}`}
    role="tab"
    aria-controls={name}
    aria-selected={selected}
    inert={asleep}
    onClick={() => open(name)}
    className="flex w-[210px] items-center justify-center gap-2 text-[13px] font-medium text-faint transition-opacity duration-200 inert:opacity-30 aria-selected:text-text"
  >
    <Icon />
    {label}
  </button>
)

const menuItem = 'block h-11 w-full rounded-lg px-3 text-left text-sm hover:bg-pressed active:bg-pressed'

function Header() {
  const menu = useRef<HTMLDivElement>(null)
  if (!tv.value) return null
  const { power, system } = tv.value
  const asleep = power === 'asleep'
  // Without its remote service the TV can be turned on from here, but not off.
  const hasPower = asleep || ['ready', 'connecting', 'unavailable'].includes(system.status)

  function front() {
    menu.current?.hidePopover()
    tell('front')
  }
  async function forget() {
    menu.current?.hidePopover()
    if (await tell('unpair')) paired.value = false
  }
  return (
    // It stays, or the page would scroll behind the clock of the phone.
    <header className="sticky top-0 z-1 flex h-(--header) flex-none items-center bg-bg pt-[env(safe-area-inset-top)]">
      <h1 className="flex items-center gap-[5px] text-xl tracking-[-0.02em]">
        <Mark />
        telka
      </h1>
      <p
        role="status"
        className={`ml-auto pr-2 text-[13px] text-muted transition-opacity duration-200 ${offline.value ? '' : 'opacity-0'}`}
      >
        {offline.value && 'Reconnecting'}
      </p>
      {hasPower && (
        <IconButton
          aria-label={asleep ? 'Turn the TV on' : 'Turn the TV off'}
          disabled={Boolean(switching.value)}
          onClick={() => setPower(asleep)}
          className={`disabled:text-faint disabled:opacity-100 ${asleep ? 'text-faint' : ''}`}
        >
          <Power />
        </IconButton>
      )}
      <IconButton aria-label="More" popovertarget="menu" className="-mr-3">
        <Ellipsis />
      </IconButton>
      <div ref={menu} id="menu" popover="auto">
        <button type="button" disabled={asleep} onClick={front} className={menuItem}>
          Show telka on the TV
        </button>
        <button type="button" onClick={forget} className={menuItem}>
          Forget this phone
        </button>
      </div>
    </header>
  )
}

/** Takes the place of what is playing, so that the pad below stays where it is. */
const TurnOn = () => (
  <section
    aria-label="Power"
    className="flex min-h-[194px] flex-none flex-col rounded-2xl border border-line-strong p-4 transition-opacity duration-200 starting:opacity-0"
  >
    <h2 className="text-xl tracking-[-0.03em]">The TV is off</h2>
    <p
      role="status"
      className={`mt-1 mb-5 text-sm text-pretty ${powerError.value ? 'text-accent' : 'text-muted'}`}
    >
      {powerError.value || 'It sleeps, but still listens to this phone.'}
    </p>
    <Button
      primary
      disabled={Boolean(switching.value)}
      onClick={() => setPower(true)}
      className="mt-auto h-13 w-full rounded-xl text-[15px] font-semibold disabled:border-line disabled:bg-line disabled:text-muted disabled:opacity-100"
    >
      {switching.value === 'on' ? 'Turning on' : 'Turn on'}
    </Button>
  </section>
)
