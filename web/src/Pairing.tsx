import { useEffect, useRef, useState } from 'preact/hooks'
import { paired, type Refusal, request } from './tv.ts'
import { Button, CodeField, Mark } from './ui.tsx'

export function Pairing() {
  const input = useRef<HTMLInputElement>(null)
  const [note, setNote] = useState({ text: 'Asking the TV for a code', wrong: false })
  const fail = (error: unknown) => setNote({ text: (error as Refusal).message, wrong: true })

  async function ask() {
    try {
      await request('pair/start', {})
      setNote({ text: 'It is on the screen now and works for two minutes.', wrong: false })
      input.current?.focus()
    } catch (error) {
      fail(error)
    }
  }
  async function pair(code: string) {
    try {
      await request('pair', { code })
      paired.value = true
    } catch (error) {
      fail(error)
    }
  }
  useEffect(() => void ask(), [])

  return (
    <main className="grid min-h-dvh place-items-center px-[max(24px,var(--side))] py-6">
      <div className="mb-[12dvh] w-full max-w-80">
        <Mark className="h-[42px] w-12" />
        <h1 className="mt-7 text-2xl leading-tight tracking-[-0.035em] text-balance">
          Enter the code shown on the TV
        </h1>
        <p role="status" className={`mt-2.5 min-h-[2.9em] ${note.wrong ? 'text-accent' : 'text-muted'}`}>
          {note.text}
        </p>
        <CodeField input={input} label="Six digit code" strip={/\D/g} onCode={pair} numeric />
        <Button onClick={ask}>Show the code again</Button>
      </div>
    </main>
  )
}
