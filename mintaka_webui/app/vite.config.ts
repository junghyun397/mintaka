import { defineConfig } from 'vite'
import solidPlugin from '@solidjs/vite-plugin'
import tailwindcss from "@tailwindcss/vite"

export default defineConfig({
    plugins: [
        solidPlugin(),
        tailwindcss(),
    ],
    worker: {
        format: "es",
    },
    server: {
        port: 3000,
        headers: {
            "Cross-Origin-Opener-Policy": "same-origin",
            "Cross-Origin-Embedder-Policy": "require-corp",
        },
    },
    preview: {
        headers: {
            "Cross-Origin-Opener-Policy": "same-origin",
            "Cross-Origin-Embedder-Policy": "require-corp",
        },
    },
    build: {
        target: "esnext",
    },
})
