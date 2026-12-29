import { Gamepad2 } from 'lucide-preact'
import { AppPicture, apps, inputs, isConsole, launch, switchTo } from './Apps.tsx'
import { tv } from './tv.ts'

/** The first pinned apps and the console, one tap away. */
export function Favourites() {
  const consoles = inputs.value.filter((input) => input.parent && isConsole(input)).slice(0, 1)
  const pinned = apps.value.filter((app) => app.pinned).slice(0, 4 - consoles.length)
  if (!pinned.length && !consoles.length) return null
  const { foreground, system } = tv.value ?? {}
  return (
    <ul className="favourites grid flex-none grid-cols-4 gap-2.5 pb-3 short:hidden sideways:hidden">
      {pinned.map((app) => (
        <li key={app.package}>
          <button
            type="button"
            aria-label={`Open ${app.title}`}
            aria-current={!foreground && system?.app === app.package}
            onClick={() => launch(app)}
            className={tile}
          >
            <AppPicture app={app} className="rounded-[10px]" />
          </button>
        </li>
      ))}
      {consoles.map((input) => (
        <li key={input.id}>
          <button
            type="button"
            aria-label={`Switch to ${input.label}`}
            onClick={() => switchTo(input)}
            className={tile}
          >
            <span className="framed grid aspect-video place-items-center rounded-[10px] bg-raised">
              <Gamepad2 />
            </span>
          </button>
        </li>
      ))}
    </ul>
  )
}

const tile =
  'shrinks block w-full rounded-[10px] aria-[current=true]:outline aria-[current=true]:outline-offset-2 aria-[current=true]:outline-muted'
