import type { ButtonHTMLAttributes, PointerEventHandler, TargetedPointerEvent } from 'preact'
import { useEffect, useRef } from 'preact/hooks'

type ButtonProps = Omit<ButtonHTMLAttributes<HTMLButtonElement>, 'onClick'>
type PointerEvent = TargetedPointerEvent<HTMLButtonElement>

/**
 * A button that knows when a finger lands on it and when it leaves. `lifted` is false if the system took
 * the finger away. The attribute `data-pressed` is set at once, without waiting for the next drawing.
 */
function FingerButton(
  props: ButtonProps & { onDown: () => void; onUp?: (lifted: boolean) => void; onKey: () => void },
) {
  const { onDown, onUp, onKey, onPointerDown, ...rest } = props
  const release: PointerEventHandler<HTMLButtonElement> = (event) => {
    delete event.currentTarget.dataset.pressed
    onUp?.(event.type === 'pointerup')
  }
  return (
    <button
      type="button"
      {...rest}
      onPointerDown={(event: PointerEvent) => {
        if (event.button !== 0) return
        event.currentTarget.setPointerCapture(event.pointerId)
        event.currentTarget.dataset.pressed = ''
        navigator.vibrate?.(8)
        onPointerDown?.(event)
        onDown()
      }}
      onPointerUp={release}
      onPointerCancel={release}
      onLostPointerCapture={release}
      onContextMenu={(event) => event.preventDefault()}
      // From a keyboard or a screen reader. A finger has already been handled.
      onClick={(event) => event.detail === 0 && onKey()}
    />
  )
}

/** Acts as soon as it is touched and, with `repeats`, again and again while it is held. */
export function PressButton({
  onPress,
  repeats,
  ...rest
}: ButtonProps & { onPress: (again: boolean) => void; repeats?: boolean }) {
  const timer = useRef<Timer>(undefined)
  useEffect(() => () => clearTimeout(timer.current), [])
  const again = () => {
    onPress(true)
    timer.current = setTimeout(again, 120)
  }
  return (
    <FingerButton
      {...rest}
      onDown={() => {
        onPress(false)
        if (repeats) timer.current = setTimeout(again, 400)
      }}
      onUp={() => clearTimeout(timer.current)}
      onKey={() => onPress(false)}
    />
  )
}

interface HoldProps extends ButtonProps {
  onTap: () => void
  onHold: (phase: 'start' | 'end') => void
  /** Nothing happens on a long press, so there is no need to wait for one. */
  atOnce?: boolean
}

/** Tells a tap from a long press, which is only known once the finger is gone. */
export function HoldButton({ onTap, onHold, atOnce, ...rest }: HoldProps) {
  const timer = useRef<Timer>(undefined)
  const phase = useRef<'' | 'tap' | 'hold'>('')
  return (
    <FingerButton
      {...rest}
      onDown={() => {
        if (atOnce) return onTap()
        phase.current = 'tap'
        timer.current = setTimeout(() => {
          phase.current = 'hold'
          navigator.vibrate?.(16)
          onHold('start')
        }, 450)
      }}
      onUp={(lifted) => {
        clearTimeout(timer.current)
        if (phase.current === 'hold') onHold('end')
        else if (phase.current === 'tap' && lifted) onTap()
        phase.current = ''
      }}
      onKey={onTap}
    />
  )
}
