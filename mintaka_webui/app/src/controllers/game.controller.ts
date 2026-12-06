import type { ForwardMethod, HistoryTree } from "mintaka-provider/HistoryTree"
import {
    type AppGameState,
    type BestMove,
    buildGameStateFromHistorySource,
    emptyAppGameState,
    type HashKey,
    type Pos
} from "mintaka-provider/rusty-renju"

interface GameController {
    snapshot: () => AppGameState,
    clear: () => AppGameState,
    play: (pos: Pos) => AppGameState | "illegal",
    forward: (method: ForwardMethod) => AppGameState | "illegal",
    bulkForward: (method: ForwardMethod) => AppGameState | "illegal",
    backward: () => AppGameState | "illegal",
    bulkBackward: () => AppGameState | "illegal",
    applyBestMove: (bestMove: BestMove, historySnapshot: HistoryTree) => HashKey,
}

export function createGameController(
    initial: AppGameState,
    publish: (gameState: AppGameState) => void,
): GameController {
    let current = initial
    const gameState = () => current

    const setGameState = (next: AppGameState) => {
        current = next

        publish(next)

        return next
    }

    return {
        snapshot: gameState,
        clear: () => {
            return setGameState(emptyAppGameState())
        },
        play: (pos: Pos) => {
            if (pos ? !gameState().boardWorker.isLegalMove(pos) : true)
                return "illegal"

            const boardWorker = gameState().boardWorker.set(pos)
            const hashKey = boardWorker.hashKey()

            const historyTree = gameState().historyTree.push({ hashKey, pos })

            return setGameState({ boardWorker, historyTree })
        },
        forward: (method: ForwardMethod) => {
            const result = gameState().historyTree.forward(method)
            if (!result) return "illegal"
            const [historyTree, entry] = result

            const boardWorker = gameState().boardWorker.set(entry.pos!)

            return setGameState({ boardWorker, historyTree })
        },
        bulkForward: (method: ForwardMethod) => {
            const result = gameState().historyTree.bulkForward(method)
            if (!result) return "illegal"
            const [historyTree, entries] = result

            let boardWorker = gameState().boardWorker
            for (const entry of entries)
                boardWorker = boardWorker.set(entry.pos)

            return setGameState({ boardWorker, historyTree })
        },
        backward: () => {
            const result = gameState().historyTree.backward()
            if (!result) return "illegal"
            const [historyTree, entry] = result

            const boardWorker = gameState().boardWorker.unset(entry.pos!)

            return setGameState({ boardWorker, historyTree })
        },
        bulkBackward: () => {
            const result = gameState().historyTree.bulkBackward()
            if (!result) return "illegal"
            const [historyTree, entries] = result

            let boardWorker = gameState().boardWorker
            for (const entry of entries.reverse())
                boardWorker = boardWorker.unset(entry.pos)

            return setGameState({ boardWorker, historyTree })
        },
        applyBestMove: (bestMove: BestMove, historySnapshot: HistoryTree) => {
            let { boardWorker, historyTree } = gameState()

            if (bestMove.position_hash !== boardWorker.hashKey()) {
                const snapshot = buildGameStateFromHistorySource({
                    type: "history-tree",
                    content: historySnapshot,
                })

                boardWorker = snapshot.boardWorker
                historyTree = snapshot.historyTree
            }

            boardWorker = boardWorker.set(bestMove.best_move)
            historyTree = historyTree.push({ hashKey: boardWorker.hashKey(), pos: bestMove.best_move })

            setGameState({ boardWorker, historyTree })

            return boardWorker.hashKey()
        },
    }
}
