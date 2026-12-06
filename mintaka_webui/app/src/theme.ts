import { createEffect, onSettled } from "solid-js"
import type { PersistConfig, Theme } from "./stores/persist.config"

const removeTheme = () =>
    document.documentElement.removeAttribute("data-theme")

const applyTheme = (theme: Exclude<Theme, "system">) => {
    document.documentElement.setAttribute("data-theme", theme)
}

export function setupThemeSync(persistConfig: PersistConfig) {
    onSettled(() => {
        const mediaQueryList = window.matchMedia("(prefers-color-scheme: dark)")

        const handler = () => {
            if (persistConfig.theme === "system")
                removeTheme()
        }

        mediaQueryList.addEventListener?.("change", handler)

        return () => mediaQueryList.removeEventListener("change", handler)
    })

    createEffect(() => persistConfig.theme, theme => {
        if (theme === "system")
            removeTheme()
        else
            applyTheme(theme)
    })
}
