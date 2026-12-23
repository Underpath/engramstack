// Previous and next, along the foot of an album or artist page. It steps through the list the
// page was opened from, and the two ends join up.
import { useQuery, useQueryClient, type QueryClient } from '@tanstack/react-query'
import { Link, useLocation, useNavigate, useRouterState } from '@tanstack/react-router'
import { useEffect, useRef } from 'react'
import { albumParams, albumsQuery, Sleeve } from './AlbumGrid'
import {
  api,
  cover,
  type Album,
  type AlbumPage,
  type Artist,
  type ArtistPageData,
  type NewReleases,
  type Release,
  type ReleaseDetail,
  type Upgradable,
} from './api'
import { loosely } from './fold'
import { Glyph } from './icons'
import type { ArtistsSearch } from './pages/Artists'
import { collectionFilter } from './pages/Collection'
import { upgradeOrders } from './pages/Upgrades'
import { wishlistOrders } from './pages/Wishlist'
import type { Source } from './source'

/** How many are shown to each side of the one on the page. */
const SIDE = 5

type Item = {
  to: '/albums/$id' | '/releases/$id' | '/artists/$id'
  id: string
  title: string
  cover_id: number | null
}

/** A release that is in the collection has its album's page, not one of its own. */
const release = (r: Release): Item =>
  r.album_id === null
    ? { to: '/releases/$id', id: r.id, title: r.title, cover_id: r.cover_id }
    : { to: '/albums/$id', id: String(r.album_id), title: r.title, cover_id: r.cover_id }

async function load(source: Source): Promise<Item[]> {
  const albums = async (params: URLSearchParams) => {
    params.set('all', 'true')
    const page = await api<AlbumPage>(`/albums?${params}`)
    return page.albums.map(
      (a): Item => ({
        ...(a.id === null
          ? { to: '/releases/$id', id: a.release_group_id! }
          : { to: '/albums/$id', id: String(a.id) }),
        title: a.title,
        cover_id: a.cover_id,
      }),
    )
  }
  switch (source.list) {
    case 'collection':
      return albums(albumParams(collectionFilter(source.search)))
    case 'wishlist': {
      const list = await api<Release[]>('/releases/wishlist')
      return list.sort(wishlistOrders[source.sort] ?? wishlistOrders.year).map(release)
    }
    case 'upgrades': {
      const list = await api<Upgradable[]>('/releases/upgrades')
      return list
        .sort(upgradeOrders[source.sort] ?? upgradeOrders.gain)
        .filter((u) => u.album_id !== null)
        .map((u) => ({
          to: '/albums/$id',
          id: String(u.album_id),
          title: u.title,
          cover_id: u.cover_id,
        }))
    }
    case 'new': {
      const data = await api<NewReleases>('/releases/new')
      return [...data.upcoming, ...data.releases]
        .filter((r) => loosely(`${r.title} ${r.artist}`, source.text))
        .map(release)
    }
    case 'artist': {
      if (source.owned) {
        return albums(albumParams({ sort: 'year', artist_id: source.artist }))
      }
      const page = await api<ArtistPageData>(`/artists/${source.artist}`)
      return page.releases.filter((r) => r.album_id === null && !r.held).map(release)
    }
    case 'artists': {
      const list = await api<Artist[]>(`/artists${source.show ? `?show=${source.show}` : ''}`)
      return list
        .filter((a) => loosely(a.name, source.text))
        .map((a) => ({
          to: '/artists/$id',
          id: String(a.id),
          title: a.name,
          cover_id: a.portrait_id,
        }))
    }
  }
}

/** Fetches what a page shows, so that it can slide in complete. */
async function prepare(client: QueryClient, item: Item) {
  const known = (group: string) =>
    client.ensureQueryData({
      queryKey: ['release', group],
      queryFn: () => api<ReleaseDetail>(`/releases/${group}`),
    })
  if (item.cover_id !== null) new Image().src = cover(item.cover_id, 500)
  if (item.to === '/albums/$id') {
    const album = await client.ensureQueryData({
      queryKey: ['album', item.id],
      queryFn: () => api<Album>(`/albums/${item.id}`),
    })
    if (album.release_group_id) await known(album.release_group_id)
  } else if (item.to === '/releases/$id') {
    await known(item.id)
  } else {
    await Promise.all([
      client.ensureQueryData({
        queryKey: ['artist', item.id],
        queryFn: () => api<ArtistPageData>(`/artists/${item.id}`),
      }),
      client.ensureInfiniteQueryData(albumsQuery({ sort: 'year', artist_id: Number(item.id) })),
    ])
  }
}

/** The list to go back to. */
function Home({ source }: { source: Source }) {
  switch (source.list) {
    case 'collection':
      return (
        <Link to="/" search={source.search}>
          Collection
        </Link>
      )
    case 'wishlist':
      return (
        <Link to="/wishlist" search={{ sort: source.sort }}>
          Wishlist
        </Link>
      )
    case 'upgrades':
      return (
        <Link to="/upgrades" search={{ sort: source.sort }}>
          Upgrades
        </Link>
      )
    case 'new':
      return <Link to="/new">New releases</Link>
    case 'artist':
      return (
        <Link to="/artists/$id" params={{ id: String(source.artist) }}>
          {source.name}
        </Link>
      )
    case 'artists':
      return (
        <Link to="/artists" search={{ show: (source.show || undefined) as ArtistsSearch['show'] }}>
          Artists
        </Link>
      )
  }
}

export function Crate() {
  const path = useLocation({ select: (l) => l.pathname })
  const given = useRouterState({ select: (s) => s.location.state.crate })
  const [, kind, id] = /^\/(albums|releases|artists)\/(\d+|[0-9a-f-]{36})$/.exec(path) ?? []
  // Opened from a search or an address, an album is one of the collection, and so for artists.
  const source: Source | undefined = !kind
    ? undefined
    : (given ??
      (kind === 'albums'
        ? { list: 'collection', search: {} }
        : kind === 'artists'
          ? { list: 'artists', text: '' }
          : undefined))
  if (!source) return null
  return <Strip source={source} here={`/${kind}/$id`} id={id} />
}

function Strip({ source, here, id }: { source: Source; here: string; id: string }) {
  const client = useQueryClient()
  const navigate = useNavigate()
  // Read once, so that the order holds still while stepping, whatever changes meanwhile.
  const list = useQuery({
    queryKey: ['crate', source],
    queryFn: () => load(source),
    staleTime: Infinity,
    gcTime: 0,
  })
  const items = list.data ?? []
  const at = items.findIndex((item) => item.to === here && item.id === id)
  const count = items.length
  const wrap = (i: number) => ((i % count) + count) % count
  const before = Math.min(SIDE, Math.floor((count - 1) / 2))
  const after = Math.min(SIDE, count - 1 - before)
  const shown =
    at < 0 ? [] : Array.from({ length: before + after + 1 }, (_, k) => wrap(at - before + k))

  // Where the last press is heading, so that quick presses add up.
  const heading = useRef(at)
  useEffect(() => void (heading.current = at), [at])

  const settled = useRef<ReturnType<typeof setTimeout>>(undefined)
  const open = async (to: number, forward: boolean) => {
    const item = items[to]
    heading.current = to
    await prepare(client, item).catch(() => {})
    if (heading.current !== to) return
    const still = matchMedia('(prefers-reduced-motion: reduce)').matches
    const root = document.documentElement
    clearTimeout(settled.current)
    if (!still) root.dataset.step = forward ? 'next' : 'previous'
    await navigate({
      to: item.to,
      params: { id: item.id },
      state: { crate: source },
      replace: true,
      viewTransition: !still,
    })
    settled.current = setTimeout(() => delete root.dataset.step, 600)
  }
  const step = (by: number) => {
    if (at >= 0 && count > 1) void open(wrap(heading.current + by), by > 0)
  }

  // The arrow keys and a swipe across the page step too.
  const latest = useRef(step)
  latest.current = step
  useEffect(() => {
    // Keys and swipes that are meant for something else.
    const busy = (target: EventTarget | null, also = '') =>
      document.querySelector('dialog[open]') ||
      (target as HTMLElement).closest?.(`input, textarea, select, [contenteditable]${also}`)
    const key = (e: KeyboardEvent) => {
      if (e.altKey || e.ctrlKey || e.metaKey || e.shiftKey || busy(e.target)) return
      if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return
      e.preventDefault()
      latest.current(e.key === 'ArrowLeft' ? -1 : 1)
    }
    let start: { x: number; y: number } | undefined
    const down = (e: TouchEvent) => {
      const [t] = e.touches
      start = e.touches.length === 1 && !busy(e.target, ', .crate') ? { x: t.clientX, y: t.clientY } : undefined
    }
    const up = (e: TouchEvent) => {
      if (!start) return
      const x = e.changedTouches[0].clientX - start.x
      const y = e.changedTouches[0].clientY - start.y
      if (Math.abs(x) > 70 && Math.abs(x) > 2 * Math.abs(y)) latest.current(x < 0 ? 1 : -1)
    }
    window.addEventListener('keydown', key)
    window.addEventListener('touchstart', down, { passive: true })
    window.addEventListener('touchend', up)
    return () => {
      window.removeEventListener('keydown', key)
      window.removeEventListener('touchstart', down)
      window.removeEventListener('touchend', up)
    }
  }, [])

  if (at < 0) return null
  return (
    <>
      <p className="place">
        <span className="num">
          {(at + 1).toLocaleString()} of {count.toLocaleString()}
        </span>{' '}
        in <Home source={source} />
      </p>
      <nav className="crate" aria-label="Previous and next">
        <button
          className="previous"
          aria-label={`Previous: ${items[wrap(at - 1)].title}`}
          disabled={count < 2}
          onClick={() => step(-1)}
        >
          <Glyph name="next" />
        </button>
        <ol>
          {shown.map((i, k) => {
            const item = items[i]
            return (
              <li key={`${item.to}${item.id}`} style={{ viewTransitionName: `crate-${i}` }}>
                <button
                  aria-label={item.title}
                  title={item.title}
                  aria-current={i === at ? 'page' : undefined}
                  onClick={() => i !== at && void open(i, k > before)}
                >
                  {item.to === '/artists/$id' && item.cover_id === null ? (
                    <span className="sleeve faceless">
                      <Glyph name="person" />
                    </span>
                  ) : (
                    <Sleeve album={item} size={250} />
                  )}
                </button>
              </li>
            )
          })}
        </ol>
        <button
          className="following"
          aria-label={`Next: ${items[wrap(at + 1)].title}`}
          disabled={count < 2}
          onClick={() => step(1)}
        >
          <Glyph name="next" />
        </button>
      </nav>
    </>
  )
}
