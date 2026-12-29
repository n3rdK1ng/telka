import { signal } from '@preact/signals'
import {
  ChevronUp,
  CircleDot,
  House,
  Keyboard,
  Minus,
  Plus,
  Touchpad,
  Undo2,
  Volume2,
  VolumeX,
} from 'lucide-preact'
import type { HTMLAttributes } from 'preact'
import { useEffect, useRef } from 'preact/hooks'
import { ConnectSheet } from './ConnectSheet.tsx'
import { Favourites } from './Favourites.tsx'
import { OnScreen } from './OnScreen.tsx'
import { Player } from './Player.tsx'
import { HoldButton, PressButton } from './press.tsx'
import { SwipePad } from './SwipePad.tsx'
import { TypeSheet } from './TypeSheet.tsx'
import { enqueue, toast, tv } from './tv.ts'
import { Command, IconButton, Notice, round } from './ui.tsx'

/** Of a computer, for the keys of the TV. */
const KEYBOARD: Record<string, string> = {
  ArrowUp: 'up',
  ArrowDown: 'down',
  ArrowLeft: 'left',
  ArrowRight: 'right',
  Enter: 'ok',
  Escape: 'back',
  Backspace: 'back',
}

const press = (key: string, again = false) => enqueue('key', { key, repeat: again }, again)

export function Remote(props: HTMLAttributes<HTMLDivElement>) {
  const { hidden, inert } = props
  const openTyping = useRef<() => void>(null)

  useEffect(() => {
    if (hidden || inert) return
    function type(event: KeyboardEvent) {
      const key = KEYBOARD[event.key]
      if (!key || event.target !== document.body || document.querySelector('dialog[open]')) return
      event.preventDefault()
      if (!event.repeat || event.key.startsWith('Arrow')) press(key, event.repeat)
    }
    document.addEventListener('keydown', type)
    return () => document.removeEventListener('keydown', type)
  }, [hidden, inert])

  if (!tv.value) return null
  const { foreground, lowRam, mediaAccess, power, system } = tv.value
  const asleep = power === 'asleep'
  /** Whether the pad reaches the app on screen. */
  const reaches = foreground || ['ready', 'connecting'].includes(system.status)
  return (
    <div {...props} className="remote fades data-asleep:opacity-30">
      {!asleep && <Player />}
      {!asleep && !mediaAccess && (
        <Notice className="mt-3 sideways:col-span-full sideways:mt-0 sideways:mb-3">
          {lowRam
            ? 'telka cannot see what is playing. Android 10 and older refuse this permission on devices with little memory, so this command may have no effect:'
            : 'telka cannot see what is playing. Allow it once from a computer:'}
          <Command>adb shell cmd notification allow_listener dev.telka/.MediaListener</Command>
        </Notice>
      )}
      <ConnectSheet />

      <div
        className={`mt-5 mb-4 flex h-9 items-center gap-3 [grid-area:screen] short:mt-3 short:mb-2.5 sideways:my-3 ${asleep ? 'invisible' : ''}`}
      >
        <OnScreen />
        <button
          type="button"
          aria-label="Type on the TV"
          onClick={() => openTyping.current?.()}
          className={`${round} fades relative -mr-2 ${reaches && !foreground ? '' : 'invisible opacity-0'}`}
        >
          <Keyboard />
          {/* A text field on the TV has the focus. */}
          <i
            className={`fades absolute top-[9px] right-[7px] size-[7px] rounded-full bg-accent ring-2 ring-bg ${system.field ? '' : 'opacity-0'}`}
          />
        </button>
      </div>
      <TypeSheet open={openTyping} />

      {!asleep && <Favourites />}
      <div className={`pad fades ${reaches ? '' : 'opacity-35'}`}>
        {swiping.value ? <SwipePad press={press} /> : <Arrows />}
        <IconButton
          aria-label={swiping.value ? 'Use arrows' : 'Use swipes'}
          onClick={togglePad}
          className="absolute -right-10 -bottom-2 text-faint"
        >
          {swiping.value ? <CircleDot /> : <Touchpad />}
        </IconButton>
      </div>
      <div className="mt-6 grid grid-cols-[56px_56px_1fr] gap-3 pb-5 [grid-area:keys] short:mt-4 short:pb-3 sideways:m-0 sideways:grid-cols-2 sideways:content-center sideways:p-0">
        <Key name="back" label="Back" dimmed={!reaches}>
          <Undo2 />
        </Key>
        <PressButton aria-label="Home" onPress={() => press('home')} className={keyStyle}>
          <House />
        </PressButton>
        <Volume />
      </div>
    </div>
  )
}

const keyStyle =
  'shrinks grid h-14 touch-none place-items-center rounded-[14px] border border-line data-pressed:bg-pressed'

/** OK and Back do something else in many apps when they are held. telka itself knows no long press. */
function Key(props: {
  name: 'ok' | 'back'
  label: string
  dimmed?: boolean
  className?: string
  children: preact.ComponentChildren
}) {
  const { name, label, dimmed, className = keyStyle, children } = props
  return (
    <HoldButton
      aria-label={label}
      atOnce={tv.value?.foreground}
      onTap={() => press(name)}
      onHold={(hold) => enqueue('key', { key: name, hold })}
      className={`${className} ${dimmed ? 'opacity-35' : ''}`}
    >
      {children}
    </HoldButton>
  )
}

/** Four quarters of a circle, turned by 45 degrees so that each points in its direction. */
const ARROWS = {
  up: '-translate-x-2.5 -translate-y-2.5 -rotate-45',
  right: 'translate-x-2.5 -translate-y-2.5 rotate-45',
  left: '-translate-x-2.5 translate-y-2.5 rotate-225',
  down: 'translate-x-2.5 translate-y-2.5 rotate-135',
}

/** Each phone remembers which pad it uses. */
const swiping = signal(localStorage.getItem('pad') === 'swipe')
function togglePad() {
  swiping.value = !swiping.value
  localStorage.setItem('pad', swiping.value ? 'swipe' : 'arrows')
}

const Arrows = () => (
  <>
    <div className="absolute inset-0 grid rotate-45 grid-cols-2 grid-rows-2 gap-px overflow-hidden rounded-full border border-line-strong bg-line">
      {Object.entries(ARROWS).map(([key, turn]) => (
        // Used hundreds of times a day, so the press shows at once and nothing moves.
        <PressButton
          key={key}
          aria-label={key}
          onPress={(again) => press(key, again)}
          repeats
          className="grid touch-none place-items-center bg-raised text-muted capitalize data-pressed:bg-pressed data-pressed:text-text"
        >
          <ChevronUp className={`size-6 ${turn}`} />
        </PressButton>
      ))}
    </div>
    <Key
      name="ok"
      label="OK"
      className="shrinks absolute inset-[31%] touch-none rounded-full border border-line-strong bg-bg text-base font-semibold ring-6 ring-bg data-pressed:bg-text data-pressed:text-bg data-pressed:duration-0"
    >
      OK
    </Key>
  </>
)

function Volume() {
  const check = useRef<Timer>(undefined)
  if (!tv.value) return null
  const { level, muted } = tv.value.volume

  function change(action: 'up' | 'down' | 'mute', again: boolean) {
    enqueue('volume', { action }, again)
    clearTimeout(check.current)
    if (!tv.value) return
    const { system, volume } = tv.value
    const atTheEnd =
      (action === 'up' && volume.level >= volume.max) || (action === 'down' && volume.level === 0)
    // The keys of the TV's remote service may also reach a soundbar, whose volume nobody reports.
    if (system.status === 'ready' || volume.fixed || atTheEnd) return
    const before = JSON.stringify(volume)
    check.current = setTimeout(() => {
      if (JSON.stringify(tv.value?.volume) !== before) return
      toast('The TV ignored that. Its speakers may be controlled elsewhere.')
    }, 1500)
  }
  const style = 'flex touch-none items-center justify-center gap-1.5 data-pressed:bg-pressed'
  return (
    // biome-ignore lint/a11y/useSemanticElements: a fieldset is for forms.
    <div
      role="group"
      aria-label="Volume"
      className="grid h-14 grid-cols-[1fr_1.2fr_1fr] overflow-hidden rounded-[14px] border border-line sideways:col-span-full"
    >
      <PressButton
        aria-label="Volume down"
        onPress={(again) => change('down', again)}
        repeats
        className={style}
      >
        <Minus />
      </PressButton>
      <PressButton aria-label="Mute" onPress={() => change('mute', false)} className={style}>
        {muted || level === 0 ? <VolumeX /> : <Volume2 />}
        <span className="min-w-[2ch] text-sm font-medium tabular-nums">{level}</span>
      </PressButton>
      <PressButton aria-label="Volume up" onPress={(again) => change('up', again)} repeats className={style}>
        <Plus />
      </PressButton>
    </div>
  )
}
