import { Delete } from 'lucide-preact'
import type { RefObject } from 'preact'
import { useImperativeHandle, useRef, useState } from 'preact/hooks'
import { edit } from './format.ts'
import { PressButton } from './press.tsx'
import { enqueue, type Refusal, request, tv } from './tv.ts'
import { Button, fieldBox, Sheet, sheetBody } from './ui.tsx'

/**
 * Types into the field that has the focus on the TV. That one and the one here start out equal in what was
 * typed here, so only the difference is sent. One request at a time, and each takes along everything typed
 * meanwhile.
 */
export function TypeSheet({ open }: { open: RefObject<(() => void) | null> }) {
  const sheet = useRef<HTMLDialogElement>(null)
  const input = useRef<HTMLInputElement>(null)
  /** What the TV has got so far. */
  const sent = useRef('')
  const entered = useRef(false)
  const busy = useRef(false)
  const [problem, setProblem] = useState('')

  // From the tap itself, because iOS opens its keyboard only then.
  useImperativeHandle(open, () => () => {
    if (!input.current) return
    input.current.value = sent.current = ''
    setProblem('')
    sheet.current?.showModal()
    input.current.focus()
  })

  async function send() {
    const field = input.current
    if (busy.current || !field) return
    busy.current = true
    while (field.value !== sent.current || entered.current) {
      const target = field.value
      const enter = entered.current
      const change = edit(sent.current, target)
      entered.current = false
      sent.current = target
      try {
        await request('text', { ...change, enter })
        setProblem('')
      } catch (error) {
        setProblem((error as Refusal).message)
      }
      if (enter) {
        // Something may have been typed since.
        field.value = field.value.startsWith(target) ? field.value.slice(target.length) : ''
        sent.current = ''
      }
    }
    busy.current = false
  }

  /** Also deletes what was in the field on the TV before. */
  function erase() {
    const field = input.current
    if (!field?.value) return enqueue('text', { delete: 1 }, true)
    field.value = [...field.value].slice(0, -1).join('')
    send()
  }

  const field = tv.value?.system.field
  let note = 'The TV reports no text field. If nothing appears, select one with the pad first.'
  if (field) note = field.label ? `Typing into “${field.label}”` : 'Typing into the field on the TV'
  return (
    <Sheet sheet={sheet} title="Type on the TV">
      <form
        className={sheetBody}
        onSubmit={(event) => {
          event.preventDefault()
          entered.current = true
          send()
        }}
      >
        <p role="status" className={problem && 'text-accent'}>
          {problem || note}
        </p>
        <div className={fieldBox}>
          <input
            ref={input}
            type="text"
            aria-label="Type on the TV"
            autoComplete="off"
            autoCapitalize="off"
            maxLength={200}
            enterkeyhint="search"
            onInput={send}
            onKeyDown={(event) => event.key === 'Backspace' && !event.currentTarget.value && erase()}
          />
          <PressButton
            aria-label="Delete the last character"
            onPress={erase}
            repeats
            // Otherwise the tap would take the focus from the field and close the keyboard.
            onPointerDown={(event) => event.preventDefault()}
            className="shrinks grid size-10 touch-none place-items-center rounded-full text-muted data-pressed:bg-pressed"
          >
            <Delete />
          </PressButton>
          <Button primary type="submit" className="min-h-10">
            Enter
          </Button>
        </div>
      </form>
    </Sheet>
  )
}
