import { useEffect, useState } from 'preact/hooks'
import { received } from './tv.ts'

/**
 * Loads a list again whenever its number changes. After a failure it tries again the next time the TV says
 * something.
 */
export function useList(revision: number | undefined, load: () => Promise<unknown>) {
  const [failed, setFailed] = useState(false)
  const attempt = failed ? received.value : 0
  // `revision` and `attempt` only say when to load.
  useEffect(() => {
    load().then(
      () => setFailed(false),
      () => setFailed(true),
    )
  }, [revision, attempt])
}
