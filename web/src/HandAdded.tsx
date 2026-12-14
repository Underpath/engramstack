import { type Release } from './api'
import type { CollectionSearch } from './pages/Collection'
import type { Source } from './source'
import { heldNames, ReleaseCard } from './releases'
import { Empty } from './ui'

const names = new Intl.Collator(undefined, { sensitivity: 'base', numeric: true })
const orders: Record<string, (a: Release, b: Release) => number> = {
  artist: (a, b) =>
    names.compare(a.artist_sort, b.artist_sort) ||
    (a.date ?? '9999').localeCompare(b.date ?? '9999') ||
    names.compare(a.title, b.title),
  title: (a, b) => names.compare(a.title, b.title),
  year: (a, b) => (b.date ?? '').localeCompare(a.date ?? '') || names.compare(a.title, b.title),
}

/** What is owned only on vinyl, CD and the like: added manually, as no folder scan can find it. */
export const addedByHand = (held: Release[] | undefined) => held?.filter((r) => r.album_id === null)

/** The collection's filters and order, applied to those. */
export function narrowByHand(list: Release[], search: CollectionSearch) {
  const words = search.q?.toLowerCase()
  const year = (r: Release) => Number(r.date?.slice(0, 4)) || undefined
  return list
    .filter(
      (r) =>
        (!words || `${r.title} ${r.artist}`.toLowerCase().includes(words)) &&
        (!search.type || r.primary_type?.toLowerCase() === search.type) &&
        (!search.status || r.status_id === search.status) &&
        (!search.wishlisted || r.wishlisted) &&
        (!search.from || (year(r) ?? 0) >= search.from) &&
        (!search.to || (year(r) ?? 9999) <= search.to),
    )
    .sort(orders[search.sort ?? 'artist'] ?? orders.artist)
}

export function HandAdded({ list, source }: { list: Release[]; source: Source }) {
  if (list.length === 0) {
    return (
      <Empty title="Nothing added manually">
        <p>
          To add something you own on vinyl, CD or the like, open it from its artist’s page and
          choose its Media.
        </p>
      </Empty>
    )
  }
  return (
    <ul className="shelf">
      {list.map((r) => (
        <li key={r.id}>
          <ReleaseCard release={r} source={source}>
            <span className="card-sub">{r.artist}</span>
            <span className="card-sub">{r.held && heldNames[r.held]}</span>
          </ReleaseCard>
        </li>
      ))}
    </ul>
  )
}
