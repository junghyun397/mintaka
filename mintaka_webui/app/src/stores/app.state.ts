import type { AppGameState, HashKey } from "mintaka-provider/rusty-renju"
import { type Accessor, createSignal, createStore, type Setter, type StoreSetter } from "solid-js"
import type { MintakaRuntime } from "../controllers/runtime.controller"

export type AppState = {
    readonly mintakaRuntime: Accessor<MintakaRuntime>,
    readonly setMintakaRuntime: Setter<MintakaRuntime>,

    readonly gameState: Accessor<AppGameState>,
    readonly setGameState: Setter<AppGameState>,

    readonly winRateTable: Record<HashKey, number>,
    readonly setWinRateTable: StoreSetter<Record<HashKey, number>>,
}

export function createAppState(initial: AppGameState): AppState {
    const [mintakaRuntime, setMintakaRuntime] = createSignal<MintakaRuntime>(undefined)
    const [gameState, setGameState] = createSignal(initial)

    const [winRateTable, setWinRateTable] = createStore<Record<HashKey, number>>({})

    return {
        mintakaRuntime, setMintakaRuntime,
        gameState, setGameState,
        winRateTable, setWinRateTable,
    }
}
