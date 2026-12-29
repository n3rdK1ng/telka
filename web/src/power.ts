import { signal } from '@preact/signals'
import { Refusal, request, toast, tv } from './tv.ts'

// A TV with "Fast Boot" still answers while it is off, and telka can wake it.

/** What the TV has been asked to do. Until it has settled, a second tap would undo the first. */
export const switching = signal<'' | 'on' | 'off' | 'done'>('')
export const powerError = signal('')
const SETTLING = 2300

export async function setPower(on: boolean) {
  if (switching.value) return
  switching.value = on ? 'on' : 'off'
  powerError.value = ''
  navigator.vibrate?.(8)
  if (!on) toast('Turning the TV off')
  try {
    const { state } = await request<{ state: 'on' | 'asleep' }>('power', { on }, 20_000)
    if (tv.value) tv.value = { ...tv.value, power: state }
    // Another phone was faster, or the TV asks first.
    if (!on && state === 'on') toast('The TV is still on')
  } catch (error) {
    if (!(error instanceof Refusal)) throw error
    if (on) powerError.value = error.message
    else if (error.status !== 401) toast(error.message)
  }
  switching.value = 'done'
  setTimeout(() => {
    switching.value = ''
  }, SETTLING)
}
