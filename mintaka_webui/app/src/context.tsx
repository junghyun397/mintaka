import { WEB_WORKER_READY } from "mintaka-provider/config"
import type { ForwardMethod, HistoryTree } from "mintaka-provider/HistoryTree"
import type { Configs, MintakaStatics } from "mintaka-provider/mintaka"
import type { MintakaRuntimeState } from "mintaka-provider/mintaka.runtime"
import type { MintakaServerConfig } from "mintaka-provider/provider/mintaka.server.provider"
import {
    type AppGameState, type BoardDescribe, buildGameStateFromHistorySource, type Color, type Config, emptyAppGameState,
    type HashKey, type History, type Pos,
} from "mintaka-provider/rusty-renju"
import { assertNever } from "mintaka-provider/utils/never"
import { type Accessor, createContext, createMemo, createProjection, createSignal, latest, onSettled, type ParentProps,
    type Store, snapshot,
} from "solid-js"
import { createGameController } from "./controllers/game.controller"
import { createRuntimeController, type MintakaRuntimeType } from "./controllers/runtime.controller"
import { type AppSettings, createAppSettingsStore } from "./stores/app.settings"
import { createAppState } from "./stores/app.state"
import {
    createPersistConfigStore, defaultPersistConfig, nextHistoryDisplay, nextTheme, normalizePersistConfig,
    type PersistConfig,
} from "./stores/persist.config"
import { setupThemeSync } from "./theme"
import { parseUrlParams, setupUrlSync } from "./url"
import { filter, flatmap } from "./utils/undefined"

interface AppActions {
    readonly loadWorkerRuntime: () => void,
    readonly switchServerRuntime: () => void,
    readonly loadServerRuntime: (config: MintakaServerConfig) => void,
    readonly cycleTheme: () => void,
    readonly cycleHistoryDisplay: () => void,
    readonly toggleZoomBoard: () => void,
    readonly updateConfig: (config: Config) => void,
    readonly restoreDefaultConfig: () => void,
    readonly resetAppData: () => void,
}

interface AppSelectors {
    readonly settingsRevision: Accessor<number>,
    readonly winRateTable: Store<Record<HashKey, number>>,
}

interface RuntimeSelectors {
    readonly runtimeType: Accessor<MintakaRuntimeType | undefined>,
    readonly runtimeState: Accessor<MintakaRuntimeState | undefined>
    readonly isReady: Accessor<boolean>,
    readonly inComputing: Accessor<boolean>,
    readonly configs: Accessor<Configs | undefined>,
    readonly statics: Accessor<MintakaStatics | undefined>,
    readonly version: Accessor<string | undefined>,
}

interface GameActions {
    readonly clear: () => void,
    readonly play: (pos: Pos) => void,
    readonly forward: (method: ForwardMethod) => void,
    readonly bulkForward: (method: ForwardMethod) => void,
    readonly backward: () => void,
    readonly bulkBackward: () => void,
    readonly start: () => void,
    readonly pause: () => void,
    readonly abort: () => void,
}

interface GameSelectors {
    readonly historyTree: Accessor<HistoryTree>,
    readonly history: Accessor<History>,
    readonly sequenceMap: Accessor<Map<Pos, number>>,
    readonly boardDescribe: BoardDescribe,
    readonly finished: Accessor<boolean>,
}

type AppContext = {
    readonly appActions: AppActions,
    readonly appSelectors: AppSelectors,
    readonly runtimeSelectors: RuntimeSelectors,

    readonly gameActions: GameActions,
    readonly gameSelectors: GameSelectors,

    readonly persistConfig: PersistConfig,

    readonly appSettings: AppSettings,
}

export const AppContext = createContext<AppContext>()

export function AppContextProvider(props: ParentProps<{ serverReady: boolean }>) {
    const initialUrlParam = parseUrlParams()

    const initialGameState =
        flatmap(initialUrlParam.moves, history =>
            buildGameStateFromHistorySource({
                type: "history",
                content: history,
            }),
        ) ?? emptyAppGameState()

    const appState = createAppState(initialGameState)

    const [settingsRevision, setSettingsRevision] = createSignal(0)

    const serverReady = props.serverReady

    const [persistConfig, setPersistConfig] = createPersistConfigStore(serverReady)

    const gameController = createGameController(initialGameState, appState.setGameState)

    const setWinRateTable = (hash: HashKey, color: Color, winRate: number) => {
        appState.setWinRateTable(table => {
            table[hash] = color === "Black" ? winRate : -winRate
        })
    }

    const runtimeController = createRuntimeController(
        appState.setMintakaRuntime,
        setWinRateTable,
        gameController.applyBestMove,
    )

    const [appSettings, setAppSettings] = createAppSettingsStore(initialUrlParam)

    const historyTree = createMemo(() => appState.gameState().historyTree)

    const history = createMemo(() => historyTree().toHistory())

    const sequenceMap = createMemo(() => new Map(
        history()
            .filter(maybePos => maybePos !== undefined)
            .map((pos, index) => [pos!, index + 1] as const),
    ))

    const boardDescribe = createProjection<BoardDescribe>(
        () => appState.gameState().boardWorker.describe(),
        initialGameState.boardWorker.describe(),
    )

    const finished = createMemo(() => boardDescribe.winner !== undefined)

    setupThemeSync(persistConfig)

    setupUrlSync(history, () => appSettings.viewer)

    const continuePlay = async (beforeHash: HashKey, pos: Pos, next: AppGameState) => {
        try {
            if (!await runtimeController.syncPlay(beforeHash, pos)) return

            if (next.boardWorker.describe().winner !== undefined || !latest(() => appSettings.launch)) return

            runtimeController.launch(next)
        } catch (error) {
            console.error(error)
        }
    }

    const navigate = (move: () => AppGameState | "illegal") => {
        const result = move()

        if (result === "illegal") throw new Error("Illegal history navigation")
    }

    const gameActions: GameActions = {
        clear: () => {
            gameController.clear()
            void runtimeController.clear().catch(console.error)
        },
        play: pos => {
            const before = gameController.snapshot()

            if (before.boardWorker.describe().winner !== undefined)
                return

            const next = gameController.play(pos)

            if (next === "illegal") return

            void continuePlay(before.boardWorker.hashKey(), pos, next)
        },
        forward: method => navigate(() => gameController.forward(method)),
        bulkForward: method => navigate(() => gameController.bulkForward(method)),
        backward: () => navigate(gameController.backward),
        bulkBackward: () => navigate(gameController.bulkBackward),
        start: () => {
            setAppSettings(settings => {
                settings.launch = true
                settings.viewer = false
            })

            runtimeController.launch(gameController.snapshot())
        },
        pause: () => {
            setAppSettings(settings => {
                settings.launch = false
            })
        },
        abort: () => {
            runtimeController.abort()

            setAppSettings(settings => {
                settings.launch = false
            })
        },
    }

    const appActions: AppActions = {
        loadWorkerRuntime: () => {
            if (!WEB_WORKER_READY) return

            setPersistConfig(config => {
                config.selectedProviderType = "worker"
            })

            runtimeController.loadWorkerRuntime()
        },
        switchServerRuntime: () => {
            setPersistConfig(config => {
                config.selectedProviderType = "server"
            })

            runtimeController.unloadRuntime()
        },
        loadServerRuntime: config => {
            const serverConfig = snapshot(config)

            setPersistConfig(draft => {
                draft.selectedProviderType = "server"
                draft.serverConfig = serverConfig
            })

            runtimeController.tryLoadServerRuntime(serverConfig)
        },
        cycleTheme: () => setPersistConfig(config => {
            config.theme = nextTheme(config.theme)
        }),
        cycleHistoryDisplay: () => setPersistConfig(config => {
            config.historyDisplay = nextHistoryDisplay(config.historyDisplay)
        }),
        toggleZoomBoard: () => setPersistConfig(config => {
            config.zoomBoard = !config.zoomBoard
        }),
        updateConfig: runtimeController.updateConfig,
        restoreDefaultConfig: runtimeController.restoreDefaultConfig,
        resetAppData: () => {
            setPersistConfig(() => normalizePersistConfig(defaultPersistConfig(serverReady)))

            setSettingsRevision(revision => revision + 1)
        },
    }

    const appSelectors: AppSelectors = {
        settingsRevision,
        winRateTable: appState.winRateTable,
    }

    const runtimeSelectors: RuntimeSelectors = {
        runtimeType: createMemo(() => appState.mintakaRuntime()?.type),
        runtimeState: createMemo(() =>
            flatmap(appState.mintakaRuntime(), runtime => runtime.type === "ready" ? runtime.state : undefined),
        ),
        isReady: createMemo(() =>
            flatmap(appState.mintakaRuntime(), runtime => runtime.type === "ready" && runtime.state.type === "idle" && !finished()) ?? false,
        ),
        inComputing: createMemo(() =>
            flatmap(appState.mintakaRuntime(), runtime => runtime.type === "ready" && runtime.state.type !== "idle") ?? false,
        ),
        configs: createMemo(() =>
            filter(appState.mintakaRuntime(), runtime => runtime.type === "ready")?.configs,
        ),
        statics: createMemo(() =>
            filter(appState.mintakaRuntime(), runtime => runtime.type === "ready")?.statics,
        ),
        version: createMemo(() =>
            filter(appState.mintakaRuntime(), runtime => runtime.type === "ready")?.provider.version,
        ),
    }

    const gameSelectors: GameSelectors = {
        historyTree,
        history,
        sequenceMap,
        boardDescribe,
        finished,
    }

    onSettled(() => {
        if (!appSettings.viewer) {
            switch (persistConfig.selectedProviderType) {
                case "worker": {
                    runtimeController.loadWorkerRuntime()
                    break
                }
                case "server": {
                    if (persistConfig.serverConfig !== undefined)
                        runtimeController.tryLoadServerRuntime(snapshot(persistConfig.serverConfig))
                    break
                }
                default: assertNever(persistConfig.selectedProviderType)
            }
        }

        return runtimeController.unloadRuntime
    })

    return <AppContext
        value={{
            appActions,
            appSelectors,
            runtimeSelectors,

            gameActions,
            gameSelectors,

            persistConfig,

            appSettings,
        }}
        children={props.children}
    />
}
