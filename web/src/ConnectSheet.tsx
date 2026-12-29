import { useRef, useState } from 'preact/hooks'
import { type Refusal, request, toast, tv } from './tv.ts'
import { Button, CodeField, Notice, Sheet, sheetBody } from './ui.tsx'

/** Connects telka to the TV's own remote service, which it uses to control other apps. */
export function ConnectSheet() {
  const sheet = useRef<HTMLDialogElement>(null)
  const input = useRef<HTMLInputElement>(null)
  /** Answers to anything but the latest attempt come too late. 0 means that there is none. */
  const attempt = useRef(0)
  const [asking, setAsking] = useState(false)
  const [note, setNote] = useState({ text: '', wrong: false })
  const fail = (error: unknown) => setNote({ text: (error as Refusal).message, wrong: true })

  async function ask() {
    // At once, because iOS opens its keyboard only in answer to a tap.
    input.current?.focus()
    const mine = ++attempt.current
    setAsking(true)
    setNote({ text: 'Asking the TV for a code', wrong: false })
    let problem: unknown
    // The first time, telka also makes a key for itself, which is slow on a TV.
    await request('system/pair/start', {}, 60_000).catch((error) => {
      problem = error
    })
    if (mine !== attempt.current) return
    setAsking(false)
    if (problem) fail(problem)
    else setNote({ text: 'Type the six characters that the TV shows now.', wrong: false })
  }
  async function connect(code: string) {
    try {
      await request('system/pair', { code }, 30_000)
      attempt.current = 0
      sheet.current?.close()
      toast('Connected. The pad now works in every app.')
    } catch (error) {
      fail(error)
    }
  }
  function close() {
    // Takes the code off the TV.
    if (attempt.current) request('system/pair/cancel', {}, 30_000).catch(() => {})
    attempt.current = 0
  }

  if (!tv.value) return null
  const { power, system } = tv.value
  const { status, missing_relay: relay } = system
  const unavailable = relay
    ? `The relay at ${relay} does not answer. telka needs it to reach the TV’s remote service. Check that it is running.`
    : 'The TV’s remote service does not answer. It may be disabled in the TV’s settings, under Apps, or have forgotten telka.'
  const reason = {
    unpaired: 'So far the pad moves only telka. Connect it to the TV’s own remote service once.',
    refused: 'The TV and telka no longer trust each other. Connect them again.',
    unavailable,
    connecting: '',
    ready: '',
  }[status]
  return (
    <>
      {reason && power === 'on' && (
        <Notice className="mt-3 flex items-center justify-between gap-4 sideways:col-span-full sideways:mt-0 sideways:mb-3">
          <div>
            <h2 className="text-sm text-text">Control other apps</h2>
            <p className="mt-0.5 text-pretty">{reason}</p>
          </div>
          {/* Connecting again does not bring back a relay. */}
          {!(status === 'unavailable' && relay) && (
            <Button
              primary
              onClick={() => {
                sheet.current?.showModal()
                ask()
              }}
            >
              Connect
            </Button>
          )}
        </Notice>
      )}
      <Sheet sheet={sheet} title="Control other apps" onClose={close}>
        <div className={sheetBody}>
          <p role="status" className={note.wrong ? 'text-accent' : ''}>
            {note.text}
          </p>
          <div className="max-w-[340px]">
            <CodeField input={input} label="Six character code" strip={/[^0-9A-F]/g} onCode={connect} />
          </div>
          <Button disabled={asking} onClick={ask}>
            Get a new code
          </Button>
        </div>
      </Sheet>
    </>
  )
}
