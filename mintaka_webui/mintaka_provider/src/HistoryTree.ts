import type { Color, HashKey, History, MaybePos } from "../../../rusty_renju_wasm/pkg"

export type HistoryEntry = {
    hashKey: HashKey,
    pos: MaybePos,
}

export type ForwardMethod = "continue" | "return"

export type HistoryTreeNode =
    | { type: "history", history: History }
    | {
        type: "branch",
        current?: History,
        currentBranchHead: History,
        branchHead: History,
        before: HistoryTreeNode,
    }

export class HistoryTree {
    private readonly root?: HistoryTree
    private readonly history: readonly HistoryEntry[]
    private readonly top: number

    constructor(root: HistoryTree | undefined, history: readonly HistoryEntry[], top?: number) {
        this.root = root
        this.history = history
        this.top = top ?? history.length
    }

    get length(): number {
        return (this.root?.length ?? 0) + this.top
    }

    get backwardable(): boolean {
        return this.top > 0 || !!this.root?.backwardable
    }

    get forwardable(): boolean {
        return this.top < this.history.length || (this.top === 0 && !!this.root?.forwardable)
    }

    get bulkForwardable(): boolean {
        return !this.inBranchHead && this.top < this.history.length
    }

    get inBranchHead(): boolean {
        return this.root !== undefined && this.top === 0
    }

    get playerColor(): Color {
        return this.length % 2 === 0 ? "Black" : "White"
    }

    linear(): HistoryEntry[] {
        const acc = [this.history.slice(0, this.top)]

        let current = this.root
        while (current) {
            acc.push(current.history.slice(0, current.top))
            current = current.root
        }

        return acc.reverse().flat()
    }

    toHistory(): History {
        return this.linear().map(entry => entry.pos)
    }

    tree(): HistoryTreeNode {
        if (!this.root)
            return { type: "history", history: this.toHistory() }

        const branch = {
            type: "branch",
            currentBranchHead: this.root.linear().concat(this.history.slice(0, 1)).map(entry => entry.pos),
            branchHead: this.root.nextHistory(),
            before: this.root.tree(),
        } as const

        return this.inBranchHead ? branch : {
            ...branch,
            current: this.toHistory(),
        }
    }

    private nextHistory(): History {
        return this.linear().concat(this.history.slice(this.top, this.top + 1)).map(entry => entry.pos)
    }

    push(entry: HistoryEntry): HistoryTree {
        if (this.top < this.history.length) {
            if (this.top === 0 && this.root && this.history[0].pos === entry.pos)
                return new HistoryTree(
                    this.root.root,
                    this.root.history.slice(0, this.root.top).concat(entry, this.history.slice(1)),
                    this.root.top + 1,
                )

            return new HistoryTree(this, [entry])
        } else
            return new HistoryTree(this.root, this.history.concat(entry))
    }

    backward(): [HistoryTree, HistoryEntry] | undefined {
        if (this.top === 0)
            return this.root?.backward()
        else if (this.top === 1 && this.root)
            return [new HistoryTree(this.root, this.history, 0), this.history[0]]
        else
            return [new HistoryTree(this.root, this.history, this.top - 1), this.history[this.top - 1]]
    }

    bulkBackward(): [HistoryTree, HistoryEntry[]] | undefined {
        if (this.top === 0)
            return this.root?.bulkBackward()
        else
            return [new HistoryTree(this.root, this.history, 0), this.history.slice(0, this.top)]
    }

    forward(method: ForwardMethod): [HistoryTree, HistoryEntry] | undefined {
        if (this.top === 0 && method === "return")
            return this.root?.forward("continue")

        if (this.top >= this.history.length) return undefined

        return [new HistoryTree(this.root, this.history, this.top + 1), this.history[this.top]]
    }

    bulkForward(method: ForwardMethod): [HistoryTree, HistoryEntry[]] | undefined {
        if (!this.bulkForwardable || (this.top === 0 && method === "return"))
            return undefined

        return [new HistoryTree(this.root, this.history), this.history.slice(this.top)]
    }
}

export const EmptyHistoryTree = new HistoryTree(undefined, [])
