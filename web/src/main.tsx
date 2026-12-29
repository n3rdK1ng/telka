import { render } from 'preact'
import { App } from './App.tsx'
import './index.css'
import { listen } from './tv.ts'

render(<App />, document.body)
listen()

// Browsers lay the page out as if their keyboard were not there.
visualViewport?.addEventListener('resize', () => {
  const { height, offsetTop } = visualViewport as VisualViewport
  const keyboard = Math.max(0, Math.round(innerHeight - height - offsetTop))
  document.documentElement.style.setProperty('--keyboard', `${keyboard}px`)
})

// Without a touch listener, iOS never shows the pressed state of a button.
document.addEventListener('touchstart', () => {}, { passive: true })
