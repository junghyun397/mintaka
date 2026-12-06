import type { HistoryTree } from "mintaka-provider/HistoryTree"
import {
    DefaultWorkerConfig,
    MaxWorkerConfig,
    MintakaWorkerProvider
} from "mintaka-provider/provider/mintaka.worker.provider"
import { buildMintakaRuntime, type MintakaRuntimeState } from "mintaka-provider/mintaka.runtime"
import { assertNever } from "mintaka-provider/utils/never"
import {
    createSession,
    type MintakaServerConfig,
    MintakaServerProvider
} from "mintaka-provider/provider/mintaka.server.provider"
import type { MintakaProvider } from "mintaka-provider/provider/mintaka.provider"
import {
    type AppGameState,
    type BestMove,
    calculateWinRate,
    type Color,
    type CommandResult,
    type Config,
    defaultRenjuBoard,
    type HashKey,
    type MaybePos,
} from "mintaka-provider/rusty-renju"
import { type Configs, extractStatics, type MintakaStatics } from "mintaka-provider/mintaka"
import { MINTAKA_CONFIG_VERSION } from "mintaka-provider/config"

interface RuntimeController {
    unloadRuntime: () => void,
    loadWorkerRuntime: () => void,
    tryLoadServerRuntime: (serverConfig: MintakaServerConfig) => void,
    launch: (snapshot: AppGameState) => void,
    abort: () => void,
    clear: () => Promise<void>,
    syncPlay: (beforeHash: HashKey, pos: MaybePos) => Promise<boolean>,
    updateConfig: (config: Config) => void,
    restoreDefaultConfig: () => void,
}

type MintakaProviderInstance = MintakaWorkerProvider | MintakaServerProvider

export type MintakaRuntimeType = "ready" | "loading"

export type MintakaReadyRuntime = {
    readonly type: "ready",
    readonly provider: MintakaProviderInstance,
    readonly configs: Configs,
    readonly state: MintakaRuntimeState,
    readonly statics?: MintakaStatics,
}

export type MintakaLoadingRuntime = {
    type: "loading",
    progress:
        | {
            type: "worker",
            completionRate: number,
        }
        | { type: "server" }
}

export type MintakaRuntime =
    | MintakaLoadingRuntime
    | MintakaReadyRuntime
    | undefined

export function createRuntimeController(
    publish: (runtime: MintakaRuntime) => void,
    upsertWinRate: (hash: HashKey, color: Color, winRate: number) => void,
    handleBestMove: (bestMove: BestMove, historySnapshot: HistoryTree) => HashKey,
): RuntimeController {
    const persistProviderConfigController = createPersistProviderConfigController()

    let current: MintakaRuntime

    const setRuntime = (runtime: MintakaRuntime) => {
        current = runtime

        publish(runtime)
    }

    const isCurrent = (provider: MintakaProvider) =>
        current?.type === "ready" && current.provider === provider

    const handleCommandResult = (provider: MintakaProvider, result: CommandResult) => {
        if (!isCurrent(provider) || current?.type !== "ready" || current.state.type !== "idle") return

        setRuntime({ ...current, state: current.state.commandResult(result) })
    }

    const syncPlay = async (hash: HashKey, pos: MaybePos) => {
        const runtime = current

        if (runtime?.type !== "ready" || runtime.state.type !== "idle")
            return false

        if (runtime.state.snapshot !== hash) return true

        const result = await runtime.provider.command({ type: "Play", content: { hash, pos } })

        handleCommandResult(runtime.provider, result)

        return isCurrent(runtime.provider)
    }

    const clear = async () => {
        const runtime = current

        if (runtime?.type !== "ready" || runtime.state.type !== "idle")
            return

        const result = await runtime.provider.command({ type: "Clear" })

        handleCommandResult(runtime.provider, result)
    }

    const subscribeRuntime = (provider: MintakaProvider) => {
        provider.subscribeResponse(response => {
            if (!isCurrent(provider) || current?.type !== "ready") return

            const runtime = current

            switch (response.type) {
                case "Begins": {
                    if (runtime.state.type !== "launched") return

                    setRuntime({ ...runtime, state: runtime.state.begins(response.content) })

                    break
                }
                case "Nodes": {
                    if (runtime.state.type !== "streaming") return

                    setRuntime({ ...runtime, statics: { ...runtime.statics!, totalNodesIn1k: response.content } })

                    break
                }
                case "Status": {
                    if (!(runtime.state.type === "begins" || runtime.state.type === "streaming")) return

                    const statics = extractStatics(response.content)

                    setRuntime({ ...runtime, state: runtime.state.status(response.content), statics })

                    upsertWinRate(response.content.hash, runtime.state.historySnapshot.playerColor, calculateWinRate(response.content.score))

                    break
                }
                case "BestMove": {
                    if (runtime.state.type === "idle") return

                    const statics = extractStatics(response.content)

                    const afterHash = handleBestMove(response.content, runtime.state.historySnapshot)

                    const color = runtime.state.historySnapshot.playerColor

                    const idle = runtime.state.bestMove(afterHash, response.content)

                    setRuntime({ ...runtime, statics })

                    upsertWinRate(response.content.position_hash, color, calculateWinRate(response.content.score))
                    upsertWinRate(afterHash, color, calculateWinRate(response.content.score))

                    void provider.command({
                        type: "Play",
                        content: { hash: response.content.position_hash, pos: response.content.best_move },
                    }).then(result => {
                        if (!isCurrent(provider) || current?.type !== "ready") return

                        setRuntime({ ...current, state: idle.commandResult(result) })
                    }).catch(error => {
                        if (!isCurrent(provider) || current?.type !== "ready") return

                        setRuntime({ ...current, state: idle })

                        console.error(error)
                    })

                    break
                }
                case "Error": {
                    console.error(response.content)
                    break
                }
                default: assertNever(response)
            }
        })
    }

    const unloadRuntime = () => {
        const runtime = current

        setRuntime(undefined)

        if (runtime?.type === "ready") runtime.provider.dispose()
    }

    const loadServerRuntime = async (serverConfig: MintakaServerConfig) => {
        unloadRuntime()

        const board = defaultRenjuBoard()
        let provider: MintakaServerProvider | undefined

        setRuntime({ type: "loading", progress: { type: "server" } })

        try {
            const config = persistProviderConfigController.load({ type: "server", config: serverConfig })

            const session = await createSession(serverConfig, { board_data: board, history: [] }, config)

            provider = new MintakaServerProvider(serverConfig, session)

            const configs = await provider.configs()

            setRuntime({ type: "ready", provider, state: buildMintakaRuntime(board.hash_key), configs })

            subscribeRuntime(provider)
        } catch (error) {
            provider?.dispose()

            setRuntime(undefined)

            console.error(error)
        }
    }

    const storeConfig = async (select: (configs: Configs) => Config) => {
        const runtime = current

        if (runtime?.type !== "ready" || runtime.state.type !== "idle")
            return

        const config = select(runtime.configs)

        await runtime.provider.config(config)

        if (!isCurrent(runtime.provider) || current?.type !== "ready") return

        setRuntime({ ...current, configs: { ...current.configs, config } })

        switch (runtime.provider.type) {
            case "worker": {
                persistProviderConfigController.set({ type: "worker" }, config)
                break
            }
            case "server": {
                persistProviderConfigController.set({ type: "server", config: runtime.provider.serverConfig }, config)
                break
            }
            default: assertNever(runtime.provider)
        }
    }

    const launch = async (snapshot: AppGameState) => {
        const runtime = current

        if (runtime?.type !== "ready" || runtime.state.type !== "idle")
            return

        const hash = snapshot.boardWorker.hashKey()
        let idle = runtime.state

        setRuntime({ ...runtime, state: idle.launch(snapshot.historyTree) })

        try {
            let response = await runtime.provider.launch(hash, runtime.configs.config.initial_timer, "Best")

            if (!isCurrent(runtime.provider)) return

            if (response === "snapshot-mismatch") {
                const result = await runtime.provider.command({
                    type: "Sync",
                    content: { board_data: snapshot.boardWorker.value(), history: snapshot.historyTree.toHistory() },
                })

                if (!isCurrent(runtime.provider)) return

                idle = idle.commandResult(result)

                setRuntime({ ...runtime, state: idle.launch(snapshot.historyTree) })

                response = await runtime.provider.launch(hash, runtime.configs.config.initial_timer, "Best")

                if (!isCurrent(runtime.provider)) return

                if (response === "snapshot-mismatch") throw new Error("Provider position does not match the game")
            }
        } catch (error) {
            if (!isCurrent(runtime.provider) || current?.type !== "ready") return

            setRuntime({ ...current, state: idle })

            throw error
        }
    }

    return {
        unloadRuntime,
        loadWorkerRuntime: () => {
            unloadRuntime()

            const board = defaultRenjuBoard()

            const config = persistProviderConfigController.load({ type: "worker" }) ?? DefaultWorkerConfig
            const configs = { default_config: DefaultWorkerConfig, max_config: MaxWorkerConfig, config }

            const provider = new MintakaWorkerProvider({ board_data: board, history: [] }, config)

            setRuntime({ type: "ready", provider, state: buildMintakaRuntime(board.hash_key), configs })

            subscribeRuntime(provider)
        },
        tryLoadServerRuntime: serverConfig => {
            void loadServerRuntime(serverConfig)
        },
        launch: snapshot => {
            void launch(snapshot).catch(console.error)
        },
        abort: () => {
            const runtime = current

            if (runtime?.type !== "ready" || runtime.state.type === "idle")
                return

            setRuntime({ ...runtime, state: runtime.state.abort() })

            runtime.provider.control({ type: "abort" })
        },
        clear,
        syncPlay,
        updateConfig: config => {
            void storeConfig(() => config).catch(console.error)
        },
        restoreDefaultConfig: () => {
            void storeConfig(configs => configs.default_config).catch(console.error)
        },
    }
}

type PersistProviderConfigSource = { type: "worker" } | { type: "server", config: MintakaServerConfig }

function buildPersistProviderConfigLabel(source: PersistProviderConfigSource): string {
    const id = source.type === "worker" ? "local" : source.config.address

    return "provider-config-" + source.type + "-" + id + MINTAKA_CONFIG_VERSION
}

function createPersistProviderConfigController(): {
    load: (source: PersistProviderConfigSource) => Config | undefined,
    set: (source: PersistProviderConfigSource, config: Config) => void,
} {
    return {
        load: (source): Config | undefined => {
            const configString = localStorage.getItem(buildPersistProviderConfigLabel(source))

            return configString === null ? undefined : JSON.parse(configString) as Config
        },
        set: (source, config) => {
            localStorage.setItem(buildPersistProviderConfigLabel(source), JSON.stringify(config))
        },
    }
}
