import { createStore } from "solid-js"
import type { UrlParams } from "../url"

export type AppSettings = {
    viewer: boolean,
    launch: boolean,
}

export function createAppSettingsStore(urlParams: UrlParams) {
    return createStore<AppSettings>({
        viewer: urlParams.viewer,
        launch: false,
    })
}
