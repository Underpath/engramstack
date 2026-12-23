import { infiniteQueryOptions, useInfiniteQuery } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { useWindowVirtualizer } from '@tanstack/react-virtual'
import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { api, cover, type AlbumCard, type AlbumPage, type Held, type Shelved } from './api'
import type { Source } from './source'

export type AlbumFilter = {
  sort: string
  q?: string
  artist_id?: number
  missing?: boolean
  type?: string
  status?: number
  wishlisted?: boolean
  manual?: boolean
  show?: string
  year_from?: number
  year_to?: number
  from?: string
}

/** The list request for these filters. */
export function albumParams(filter: AlbumFilter) {
  const params = new URLSearchParams({ sort: filter.sort })
  if (filter.q) params.set('q', filter.q)
  if (filter.artist_id) params.set('artist_id', String(filter.artist_id))
  if (filter.missing) params.set('missing', 'true')
  if (filter.type) params.set('type', filter.type)
  if (filter.status) params.set('status', String(filter.status))
  if (filter.wishlisted) params.set('wishlisted', 'true')
  if (filter.manual) params.set('manual', 'true')
  if (filter.show) params.set('show', filter.show)
  if (filter.year_from) params.set('year_from', String(filter.year_from))
  if (filter.year_to) params.set('year_to', String(filter.year_to))
  if (filter.from) params.set('from', filter.from)
  return params
}

export const albumsQuery = (filter: AlbumFilter) =>
  infiniteQueryOptions({
    queryKey: ['albums', filter],
    initialPageParam: null as AlbumPage['next'],
    queryFn: ({ pageParam }) => {
      const params = albumParams(filter)
      params.set('limit', '90')
      if (pageParam) {
        params.set('after_key', pageParam.after_key)
        params.set('after_id', pageParam.after_id)
      }
      return api<AlbumPage>(`/albums?${params}`)
    },
    getNextPageParam: (last) => last.next,
  })

export const useAlbums = (filter: AlbumFilter) => useInfiniteQuery(albumsQuery(filter))

export function Sleeve({
  album,
  size = 500,
}: {
  album: Pick<AlbumCard, 'title' | 'cover_id'>
  size?: 250 | 500 | 1200
}) {
  if (album.cover_id === null) {
    return (
      <div className="sleeve typeset" aria-hidden="true">
        <span>{album.title}</span>
      </div>
    )
  }
  return (
    <img
      className="sleeve"
      src={cover(album.cover_id, size)}
      alt=""
      loading="lazy"
      decoding="async"
    />
  )
}

/** What the badge on a cover says for something with no files. */
const mediaNames: Record<Held, string> = {
  digital: 'Digital',
  vinyl: 'Vinyl',
  cd: 'CD',
  cassette: 'Cassette',
  other: 'Other',
}

// Room for a title on two lines and the line under it.
const CAPTION = 74
const DIVIDER = 56

type Row = { divider: string } | { albums: Shelved[] }

/** Cuts the albums into rows, with a divider card wherever the letter or year changes. */
function rowsOf(albums: Shelved[], columns: number, dividers: boolean): Row[] {
  const rows: Row[] = []
  let group: string | undefined
  let row: Shelved[] = []
  for (const album of albums) {
    const next = dividers ? album.group : ''
    if (row.length && (row.length === columns || next !== group)) {
      rows.push({ albums: row })
      row = []
    }
    if (next && next !== group) rows.push({ divider: next })
    group = next
    row.push(album)
  }
  if (row.length) rows.push({ albums: row })
  return rows
}

/** A windowed grid: only the rows near the screen exist, however large the collection. */
export function AlbumGrid({
  query,
  showArtist = true,
  dividers = false,
  source,
}: {
  /** The list these belong to, for stepping through from an album's page. */
  source: Source
  query: ReturnType<typeof useAlbums>
  showArtist?: boolean
  dividers?: boolean
}) {
  const ref = useRef<HTMLDivElement>(null)
  const [layout, setLayout] = useState({ width: 0, top: 0 })
  useLayoutEffect(() => {
    const el = ref.current
    if (!el) return
    const measure = () =>
      setLayout({ width: el.clientWidth, top: el.getBoundingClientRect().top + window.scrollY })
    measure()
    const observer = new ResizeObserver(measure)
    observer.observe(el)
    return () => observer.disconnect()
  }, [])

  const albums = query.data?.pages.flatMap((p) => p.albums) ?? []
  const narrow = layout.width < 560
  const gap = narrow ? 14 : 24
  const columns = Math.max(2, Math.floor((layout.width + gap) / ((narrow ? 140 : 176) + gap)))
  const cell = (layout.width - gap * (columns - 1)) / columns
  const rowHeight = cell + CAPTION + gap
  const rows = rowsOf(albums, columns, dividers)
  const heightOf = (i: number) => ('divider' in rows[i] ? DIVIDER : rowHeight)

  const virtualizer = useWindowVirtualizer({
    count: layout.width ? rows.length : 0,
    estimateSize: heightOf,
    overscan: 3,
    scrollMargin: layout.top,
  })
  useEffect(() => virtualizer.measure(), [rowHeight, rows.length, virtualizer])

  const items = virtualizer.getVirtualItems()
  const lastRow = items.at(-1)?.index ?? 0
  const { hasNextPage, isFetchingNextPage, fetchNextPage } = query
  useEffect(() => {
    if (lastRow >= rows.length - 4 && hasNextPage && !isFetchingNextPage) fetchNextPage()
  }, [lastRow, rows.length, hasNextPage, isFetchingNextPage, fetchNextPage])

  return (
    <div ref={ref} className="grid" style={{ height: virtualizer.getTotalSize() }}>
      {items.map((item) => {
        const row = rows[item.index]
        const place = {
          transform: `translateY(${item.start - virtualizer.options.scrollMargin}px)`,
        }
        if ('divider' in row)
          return (
            <h2 key={item.key} className="divider" style={place}>
              <span>{row.divider}</span>
            </h2>
          )
        return (
          <ul
            key={item.key}
            className="grid-row"
            style={{
              ...place,
              gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))`,
              columnGap: gap,
            }}
          >
            {row.albums.map((album) => (
              <li key={album.id ?? album.release_group_id}>
                <Link
                  {...(album.id === null
                    ? { to: '/releases/$id', params: { id: album.release_group_id! } }
                    : { to: '/albums/$id', params: { id: String(album.id) } })}
                  state={{ crate: source }}
                  className="card"
                >
                  <span className="shelved">
                    <Sleeve album={album} />
                    {album.media && <span className="media-badge">{mediaNames[album.media]}</span>}
                  </span>
                  <span className="card-title" title={album.title}>
                    {album.title}
                  </span>
                  <span className="card-sub">
                    {showArtist ? album.artist : (album.year ?? 'Year unknown')}
                  </span>
                </Link>
              </li>
            ))}
          </ul>
        )
      })}
    </div>
  )
}
