import { TvMinimal } from 'lucide-preact'
import { useEffect, useState } from 'preact/hooks'
import { AppPicture, apps } from './Apps.tsx'
import { offline, tv } from './tv.ts'
import { Mark, Swap } from './ui.tsx'

interface Shown {
  title: string
  package?: string
}

const TELKA: Shown = { title: 'telka' }

/** The app in front, or nothing if the TV has not told which one it is. */
function inFront(): Shown | undefined {
  if (!tv.value) return
  const { foreground, media, system } = tv.value
  if (foreground) return TELKA
  if (media && media.package === system.app) return { package: system.app, title: media.app }
  return apps.value.find((app) => app.package === system.app)
}

export function OnScreen() {
  const app = inFront()
  const [last, setLast] = useState<Shown>()
  useEffect(() => {
    if (app) return setLast(app)
    // The name often follows a moment later, and two changes in a row would flicker.
    const timer = setTimeout(setLast, 600, { title: 'Another app' })
    return () => clearTimeout(timer)
  }, [app?.package, app?.title])

  const shown = app ?? last
  if (!shown) return <div className="flex-1" />
  return (
    <div className="grid min-w-0 flex-1">
      <Swap
        id={`${shown.package} ${shown.title}`}
        enter="animate-arrive"
        leave="animate-depart"
        className="flex min-w-0 items-center gap-3"
      >
        {shown.package ? (
          <AppPicture
            app={{ package: shown.package, title: shown.title }}
            className="w-16 flex-none rounded-lg"
          />
        ) : (
          <span className="framed grid aspect-video w-16 flex-none place-items-center rounded-lg bg-raised">
            {shown === TELKA ? <Mark /> : <TvMinimal className="text-muted" />}
          </span>
        )}
        <div className="min-w-0">
          <small className="flex items-center gap-1.5 font-label text-[10px] leading-3.5 font-medium tracking-[0.06em] text-muted uppercase">
            <i
              className={`size-[5px] rounded-full transition-colors duration-200 ${offline.value ? 'bg-line-strong' : 'bg-text'}`}
            />
            On screen
          </small>
          <p className="truncate text-[15px] leading-5 font-semibold tracking-[-0.015em]">{shown.title}</p>
        </div>
      </Swap>
    </div>
  )
}
