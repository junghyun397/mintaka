import { type Accessor, createMemo } from "solid-js"

export function useStableSignal<T>(initial: NonNullable<T>, source: () => NonNullable<T> | undefined): Accessor<NonNullable<T>> {
    return createMemo<NonNullable<T>>(previous => source() ?? previous ?? initial)
}
