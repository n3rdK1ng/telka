import { X } from 'lucide-preact'
import type { ButtonHTMLAttributes, ComponentChildren, RefObject } from 'preact'
import { useEffect, useRef, useState } from 'preact/hooks'
import { toast, tv } from './tv.ts'

/** The mark. A copy of MARK in scripts/brand.py. */
export const Mark = ({ className = 'h-3.5 w-4' }) => (
  <svg viewBox="0 0 16 14" className={`shrink-0 fill-current ${className}`} aria-hidden="true">
    <path d="M3 0h3v11h10v3H3V6H0V3h3zM8 3h8v6H8z" />
  </svg>
)

type ButtonProps = ButtonHTMLAttributes<HTMLButtonElement>

/** Fingers need 44 px, so the area to tap is larger than the button. */
export const Button = ({ primary = false, className = '', ...rest }: ButtonProps & { primary?: boolean }) => (
  <button
    type="button"
    {...rest}
    className={`shrinks relative min-h-9 rounded-lg border px-3.5 text-[13px] font-medium whitespace-nowrap after:absolute after:inset-x-0 after:-inset-y-[5px] ${
      primary
        ? 'border-text bg-text text-bg'
        : 'border-line hover:bg-raised active:bg-raised aria-pressed:border-text'
    } ${className}`}
  />
)

export const round =
  'shrinks grid size-11 place-items-center rounded-full enabled:hover:bg-raised enabled:active:bg-raised'

export const IconButton = ({ className = '', ...rest }: ButtonProps) => (
  <button type="button" {...rest} className={`${round} ${className}`} />
)

/** Around an input and its buttons. iOS zooms into text smaller than 16 px. */
export const fieldBox =
  'mt-3 flex rounded-xl border border-line p-1 focus-within:border-faint [&>input]:h-10 [&>input]:min-w-0 [&>input]:flex-1 [&>input]:px-2.5 [&>input]:text-base [&>input]:outline-0'

/** Starts with a line about what is going on. */
export const sheetBody =
  'px-5 pt-3.5 pb-[calc(20px+env(safe-area-inset-bottom))] [&>p]:min-h-[1.45em] [&>p]:text-sm [&>p]:text-pretty [&>p]:not-[.text-accent]:text-muted'

export const Notice = ({ children, className = '' }: { children: ComponentChildren; className?: string }) => (
  <aside className={`rounded-xl border border-line px-4 py-3.5 text-[13px] text-muted ${className}`}>
    {children}
  </aside>
)

/** Something to run on a computer. */
export function Command({ children }: { children: string }) {
  const code = useRef<HTMLElement>(null)
  function copy() {
    // The clipboard API needs HTTPS, which a TV on the local network cannot offer.
    if (code.current) getSelection()?.selectAllChildren(code.current)
    const copied = document.execCommand('copy')
    if (copied) getSelection()?.removeAllRanges()
    toast(copied ? 'Copied.' : 'Selected. Copy it from the menu.')
  }
  return (
    <div className="mt-2.5 flex items-center gap-3">
      <code ref={code} className="min-w-0 flex-1 text-xs wrap-anywhere text-text">
        {children}
      </code>
      <Button onClick={copy}>Copy</Button>
    </div>
  )
}

/** Slides up from the bottom. Opened with `showModal()`, because iOS opens its keyboard only within a tap. */
export function Sheet(props: {
  sheet: RefObject<HTMLDialogElement | null>
  title: string
  onClose?: () => void
  children: ComponentChildren
}) {
  const { sheet, title, onClose, children } = props
  const asleep = tv.value?.power === 'asleep'
  useEffect(() => {
    if (asleep) sheet.current?.close()
  }, [asleep, sheet])
  return (
    <dialog
      ref={sheet}
      aria-label={title}
      // Otherwise the close button gets the focus, with a ring around it.
      autofocus
      onClose={onClose}
      // A click on the dialog itself is one next to what is in it.
      onClick={(event) => event.target === event.currentTarget && event.currentTarget.close()}
      onKeyDown={(event) => event.stopPropagation()}
    >
      <div className="flex items-center justify-between border-b border-line py-2.5 pr-2.5 pl-5">
        <h2>{title}</h2>
        <IconButton aria-label="Close" onClick={() => sheet.current?.close()}>
          <X />
        </IconButton>
      </div>
      {children}
    </dialog>
  )
}

interface CodeProps {
  input: RefObject<HTMLInputElement | null>
  label: string
  /** Everything that cannot be in the code. */
  strip: RegExp
  /** Called with six characters. The field is empty again afterwards. */
  onCode: (code: string) => Promise<void>
  numeric?: boolean
}

export function CodeField({ input, label, strip, onCode, numeric }: CodeProps) {
  const [code, setCode] = useState('')
  async function type(field: HTMLInputElement) {
    const typed = field.value.toUpperCase().replace(strip, '')
    field.value = typed
    setCode(typed)
    if (typed.length < 6) return
    await onCode(typed)
    field.value = ''
    setCode('')
  }
  return (
    <label className="relative mt-4 mb-7 block">
      <span className="sr-only">{label}</span>
      <input
        ref={input}
        className="peer absolute inset-0 size-full text-base opacity-0"
        inputMode={numeric ? 'numeric' : 'text'}
        autoComplete={numeric ? 'one-time-code' : 'off'}
        autoCapitalize="characters"
        autoCorrect="off"
        spellcheck={false}
        maxLength={6}
        onInput={(event) => type(event.currentTarget)}
      />
      <span className="grid grid-cols-6 gap-2 peer-focus:*:data-current:border-text" aria-hidden="true">
        {[0, 1, 2, 3, 4, 5].map((slot) => (
          <span
            key={slot}
            data-current={slot === Math.min(code.length, 5) || undefined}
            className="grid h-14 place-items-center rounded-[10px] border border-line text-[22px] font-medium tabular-nums"
          >
            {code[slot]}
          </span>
        ))}
      </span>
    </label>
  )
}

interface SwapProps {
  /** Another one means that something else is shown. */
  id: string
  /** Classes with the animation of what comes and of what goes. */
  enter: string
  leave: string
  className?: string
  children: ComponentChildren
}

/** Lets what was shown before give way to what is shown now. Both lie in the same cell of a grid. */
export function Swap({ id, enter, leave, className = '', children }: SwapProps) {
  const [, redraw] = useState(0)
  const count = useRef(0)
  const now = useRef({ id, key: 0, children })
  const before = useRef<typeof now.current | undefined>(undefined)
  if (now.current.id !== id) {
    before.current = now.current
    now.current = { id, key: ++count.current, children }
  }
  now.current.children = children
  const old = before.current
  function forget() {
    before.current = undefined
    redraw(count.current)
  }
  return (
    <>
      {old && (
        <div
          key={old.key}
          className={`[grid-area:1/1] ${className} ${leave}`}
          aria-hidden="true"
          onAnimationEnd={forget}
        >
          {old.children}
        </div>
      )}
      <div key={now.current.key} className={`[grid-area:1/1] ${className} ${now.current.key ? enter : ''}`}>
        {children}
      </div>
    </>
  )
}
