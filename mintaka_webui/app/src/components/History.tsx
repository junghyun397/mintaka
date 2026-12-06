import { Modal, type ModalControlProps } from "./Modal"
import { createMemo, Match, Switch, useContext } from "solid-js"
import { filter } from "../utils/undefined"
import { AppContext } from "../context"
import type { HistoryTreeNode } from "mintaka-provider/HistoryTree"
import { MiniBoard } from "./MiniBoard"
import { describeHistory, type History as MoveHistory } from "mintaka-provider/rusty-renju"

export function History(props: ModalControlProps) {
    const { gameSelectors } = useContext(AppContext)!

    return <Modal
        id="history_modal"
        title="History"
        open={props.open}
        onClose={props.onClose}
    >
        <div class="flex w-full flex-col items-start">
            <HistoryTreeBoard node={gameSelectors.historyTree().tree()} />
        </div>
    </Modal>
}

function HistoryTreeBoard(props: { node: HistoryTreeNode }) {
    const history = createMemo(() => filter(props.node, valid => valid.type === "history"))
    const branch = createMemo(() => filter(props.node, valid => valid.type === "branch"))

    return <Switch>
        <Match when={history()}>{node =>
            <div class="w-50 max-w-full">
                <HistoryBoard history={node().history} />
            </div>
        }</Match>
        <Match when={branch()}>{node =>
            <div class="flex w-full flex-col items-start">
                <ShowCurrentHistory history={node().current} />
                <div class="grid w-full grid-cols-2 gap-3">
                    <HistoryBoard history={node().currentBranchHead} />
                    <HistoryBoard history={node().branchHead} />
                </div>
                <TimelineConnector />
                <HistoryTreeBoard node={node().before} />
            </div>
        }</Match>
    </Switch>
}

function ShowCurrentHistory(props: { history: MoveHistory | undefined }) {
    return <Switch>
        <Match when={props.history}>{history =>
            <>
                <div class="w-50 max-w-full">
                    <HistoryBoard history={history()} />
                </div>
                <TimelineConnector />
            </>
        }</Match>
    </Switch>
}

function TimelineConnector() {
    return <div class="flex h-5 w-50 max-w-full justify-center">
        <div class="bg-base-content/20 w-px" />
    </div>
}

function HistoryBoard(props: { history: MoveHistory }) {
    const describe = createMemo(() => describeHistory(props.history))
    const last = createMemo(() => props.history.at(-1))

    return <MiniBoard
        describe={describe()}
        lastPos={last()}
    />
}
