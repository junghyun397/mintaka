import { makePersisted } from "@solid-primitives/storage"
import { PERSIST_CONFIG_VERSION, WEB_WORKER_READY } from "mintaka-provider/config"
import type { MintakaProviderType } from "mintaka-provider/provider/mintaka.provider"
import type { MintakaServerConfig } from "mintaka-provider/provider/mintaka.server.provider"
import { createStore, onCleanup } from "solid-js"

const Themes = ["system", "dark", "light"] as const

export type Theme = typeof Themes[number]

export function nextTheme(theme: Theme): Theme {
    return Themes[(Themes.indexOf(theme) + 1) % Themes.length]
}

const HistoryDisplays = ["none", "last", "pair", "sequence"] as const

export type HistoryDisplay = typeof HistoryDisplays[number]

export function nextHistoryDisplay(historyDisplay: HistoryDisplay): HistoryDisplay {
    return HistoryDisplays[(HistoryDisplays.indexOf(historyDisplay) + 1) % HistoryDisplays.length]
}

export type PersistConfig = {
    selectedProviderType: MintakaProviderType,
    serverConfig?: MintakaServerConfig,
    theme: Theme,
    zoomBoard: boolean,
    historyDisplay: HistoryDisplay,
}

export function defaultPersistConfig(serverOrigin: boolean): PersistConfig {
    return {
        selectedProviderType: serverOrigin ? "server" : "worker",
        serverConfig: undefined,
        theme: "system",
        zoomBoard: false,
        historyDisplay: "pair",
    }
}

export function normalizePersistConfig(config: PersistConfig): PersistConfig {
    return {
        ...config,
        selectedProviderType: !WEB_WORKER_READY && config.selectedProviderType === "worker"
            ? "server"
            : config.selectedProviderType,
    }
}

export function createPersistConfigStore(serverOrigin: boolean) {
    const [persistConfig, setPersistConfig, _, dispose] = makePersisted(
        createStore(normalizePersistConfig(defaultPersistConfig(serverOrigin))),
        {
            name: "persist-config-" + PERSIST_CONFIG_VERSION,
            deserialize: value => normalizePersistConfig({ ...defaultPersistConfig(serverOrigin), ...JSON.parse(value) }),
        },
    )

    onCleanup(dispose)

    return [persistConfig, setPersistConfig] as const
}
