/* @refresh reload */
import './index.css'
import { render } from '@solidjs/web'
import { initRustyRenju } from "mintaka-provider/rusty-renju"
import { App } from "./App"

await initRustyRenju()

const serverReady = await fetch("/status", { signal: AbortSignal.timeout(3000) })
    .then(response => response.ok && response.headers.get("content-type")?.includes("application/json") === true)
    .catch(() => false)

const root = document.getElementById('root')

if (import.meta.env.DEV && !(root instanceof HTMLElement)) {
    throw new Error('Root element not found.')
}

render(() => <App serverReady={serverReady} />, root!)
