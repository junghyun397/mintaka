import { createEffect, type Element, type ParentProps } from "solid-js"
import { IconXMark } from "./icons"

export type ModalControlProps = {
    open: boolean,
    onClose: () => void,
}

export function Modal(props: ParentProps & ModalControlProps & {
    id: string,
    title: Element,
}) {
    let dialogRef: HTMLDialogElement | undefined

    createEffect(() => props.open, open => {
        if (open) {
            if (!dialogRef?.open) dialogRef?.showModal()
            return
        }

        if (dialogRef?.open) dialogRef.close()
    })

    return <dialog
        ref={ref => dialogRef = ref}
        id={props.id}
        class="modal"
        onClose={props.onClose}
    >
        <div class="modal-box bg-base-200 flex max-h-[calc(100dvh-10rem)] max-w-md flex-col p-0">
            <div class="flex items-center justify-between px-4 py-3">
                <h1 class="text font-bold">{props.title}</h1>
                <form method="dialog" class="flex items-center">
                    <button type="submit" class="btn btn-square btn-primary btn-xs p-0.5">
                        <IconXMark />
                    </button>
                </form>
            </div>
            <div class="border-base-content/10 border-t" />
            <div class="flex min-h-0 flex-1 overflow-y-auto p-4">
                {props.children}
            </div>
        </div>
        <form method="dialog" class="modal-backdrop"><button type="submit" /></form>
    </dialog>
}

export function Section(props: ParentProps & { title: string }) {
    return <div class="flex flex-col gap-1">
        <h3 class="text font-bold">{props.title}</h3>
        {props.children}
    </div>
}
