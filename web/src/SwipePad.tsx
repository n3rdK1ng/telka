import { ChevronUp } from 'lucide-preact'
import { useRef } from 'preact/hooks'
import { HoldButton } from './press.tsx'
import { enqueue, tv } from './tv.ts'

/** How far a finger moves for one step on the TV. */
const STEP = 36

const EDGES = {
  up: 'top-4 left-1/2 -translate-x-1/2',
  right: 'top-1/2 right-4 -translate-y-1/2 rotate-90',
  down: 'bottom-4 left-1/2 -translate-x-1/2 rotate-180',
  left: 'top-1/2 left-4 -translate-y-1/2 -rotate-90',
}

/** Swipe to move, tap for OK, hold for a long press. */
export function SwipePad({ press }: { press: (key: string, again?: boolean) => void }) {
  /** Where the last step was, and what the finger does. */
  const finger = useRef({ x: 0, y: 0, doing: '' as '' | 'touching' | 'swiping' | 'holding' })
  const edges = useRef<Record<string, HTMLElement | null>>({})

  function step(key: string, again: boolean) {
    press(key, again)
    navigator.vibrate?.(8)
    edges.current[key]?.animate([{ opacity: 1 }, { opacity: 0.35 }], { duration: 400, easing: 'ease-out' })
  }
  return (
    <HoldButton
      aria-label="Swipe to move, tap for OK"
      onPointerDown={({ currentTarget, offsetX, offsetY, clientX, clientY }) => {
        finger.current = { x: clientX, y: clientY, doing: 'touching' }
        follow(currentTarget, offsetX, offsetY)
      }}
      onPointerMove={({ currentTarget, offsetX, offsetY, clientX, clientY }) => {
        const { x, y, doing } = finger.current
        if (!doing) return
        follow(currentTarget, offsetX, offsetY)
        const [across, down] = [clientX - x, clientY - y]
        if (doing === 'holding' || Math.max(Math.abs(across), Math.abs(down)) < STEP) return
        const sideways = Math.abs(across) > Math.abs(down)
        const key = sideways ? (across > 0 ? 'right' : 'left') : down > 0 ? 'down' : 'up'
        step(key, doing === 'swiping')
        finger.current = { x: clientX, y: clientY, doing: 'swiping' }
      }}
      onTap={() => {
        // Without a finger, this comes from a keyboard.
        if (finger.current.doing !== 'swiping') press('ok')
        finger.current.doing = ''
      }}
      onHold={(phase) => {
        const { doing } = finger.current
        if (phase === 'end') finger.current.doing = ''
        if (doing === 'swiping') return
        if (phase === 'start') finger.current.doing = 'holding'
        // telka itself knows no long press.
        if (!tv.value?.foreground) enqueue('key', { key: 'ok', hold: phase })
        else if (phase === 'end') press('ok')
      }}
      className="group absolute inset-0 touch-none overflow-hidden rounded-[36px] border border-line-strong bg-raised"
    >
      {Object.entries(EDGES).map(([key, place]) => (
        <span
          key={key}
          ref={(edge) => {
            edges.current[key] = edge
          }}
          className={`pointer-events-none absolute opacity-35 ${place}`}
        >
          <ChevronUp className="size-6" />
        </span>
      ))}
      <span className="pointer-events-none text-[13px] text-faint transition-opacity group-data-pressed:opacity-0">
        Swipe or tap
      </span>
      <i className="pointer-events-none absolute top-0 left-0 -m-9 size-18 translate-x-(--x) translate-y-(--y) rounded-full bg-text/12 opacity-0 transition-opacity group-data-pressed:opacity-100" />
    </HoldButton>
  )
}

/** The light under the finger, moved without drawing the page again. */
function follow(pad: HTMLElement, x: number, y: number) {
  pad.style.setProperty('--x', `${x}px`)
  pad.style.setProperty('--y', `${y}px`)
}
