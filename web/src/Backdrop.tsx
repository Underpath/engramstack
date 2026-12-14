// What lies behind the pages. It is all the collection's own artwork.
import { useQuery } from '@tanstack/react-query'
import { useLocation } from '@tanstack/react-router'
import { createPortal } from 'react-dom'
import { api, cover } from './api'

/** Enough tiles to fill a tall screen; a small collection repeats. */
const TILES = 256

function shuffled(items: number[]) {
  const out = [...items]
  for (let i = out.length - 1; i > 0; i--) {
    const j = Math.floor(Math.random() * (i + 1))
    ;[out[i], out[j]] = [out[j], out[i]]
  }
  return out
}

/** Each repeat is dealt in a new order, so that no pattern shows. */
function tiles(covers: number[]) {
  const out: number[] = []
  while (covers.length && out.length < TILES) out.push(...shuffled(covers))
  return out.slice(0, TILES)
}

/** The pages that are mostly pictures. Anywhere else the wall is put out of focus, to read over. */
const GRIDS = ['/', '/new', '/artists', '/wishlist', '/upgrades']

/** A random mix of covers, tilted and dimmed, behind the pages. */
export function Wall() {
  const sharp = useLocation({ select: (l) => GRIDS.includes(l.pathname) })
  // Picked once for each visit, so the wall holds still while you move between pages. An empty
  // pick is not kept: on a new install the first scan has not finished yet.
  const wall = useQuery({
    queryKey: ['wall'],
    staleTime: Infinity,
    refetchInterval: (q) => (q.state.data?.length ? false : 10_000),
    queryFn: async () => tiles(await api<number[]>('/wall')),
  }).data
  if (!wall?.length) return null
  return (
    <div className={sharp ? 'wall' : 'wall soft'} aria-hidden="true">
      <div>
        {wall.map((id, i) => (
          <img key={i} src={cover(id, 250)} alt="" />
        ))}
      </div>
    </div>
  )
}

/** An album's own artwork, blurred, behind its page. */
export function Artwork({ coverId }: { coverId: number | null }) {
  if (coverId === null) return null
  // Outside the page, so that it fades over while the page slides past it.
  return createPortal(
    <div className="artwork" aria-hidden="true">
      <img src={cover(coverId, 500)} alt="" />
    </div>,
    document.body,
  )
}
