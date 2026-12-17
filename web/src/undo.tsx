import { type ReactNode, useState } from 'react'
import { Glyph } from './icons'
import { useChange } from './releases'
import { ErrorNote } from './ui'

/** What was taken off a list during this visit, so that each can be put back where it was. */
export function useRemoved<T extends { id: string }>(current: T[] | undefined) {
  const [removed, setRemoved] = useState<{ item: T; height: number }[]>([])
  const here = new Set(current?.map((item) => item.id))
  return {
    list: current && [...current, ...removed.map((o) => o.item).filter((o) => !here.has(o.id))],
    /** Whether this one is only held on to for its Undo. */
    gone: (item: T) => !here.has(item.id),
    /** How tall its card was, so that nothing moves when it goes. */
    heightOf: (item: T) => removed.find((o) => o.item.id === item.id)?.height,
    /** Takes the button pressed, to measure the card around it. */
    remember: (item: T, button: HTMLElement) => {
      const height = button.closest<HTMLElement>('.box')?.offsetHeight ?? 0
      setRemoved((all) => [...all.filter((o) => o.item.id !== item.id), { item, height }])
    },
  }
}

/** Stands where a card was until the page is left. */
export function Removed({
  id,
  what,
  height,
  restore,
}: {
  id: string
  what: ReactNode
  height: number | undefined
  restore: { wishlisted: true } | { upgrades: true }
}) {
  const change = useChange()
  return (
    <li className="box removed" style={{ minHeight: height }}>
      <p role="status">{what}</p>
      <button
        className="side-row"
        autoFocus
        disabled={change.isPending}
        onClick={() => change.mutate({ id, ...restore })}
      >
        <Glyph name="undo" />
        <span className="side-name">Undo</span>
      </button>
      <ErrorNote error={change.error} />
    </li>
  )
}
