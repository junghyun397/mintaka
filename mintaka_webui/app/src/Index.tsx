/* @refresh reload */
import './index.css'
import { render } from '@solidjs/web'
import { App } from "./App"
import { initRustyRenju } from "mintaka-provider/rusty-renju"

await initRustyRenju()

const root = document.getElementById('root')

if (import.meta.env.DEV && !(root instanceof HTMLElement)) {
    throw new Error('Root element not found.')
}

render(() => <App />, root!)
