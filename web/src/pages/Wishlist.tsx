import { useQuery } from '@tanstack/react-query'
import { Link, useNavigate, useSearch } from '@tanstack/react-router'
import { useState } from 'react'
import { Sleeve } from '../AlbumGrid'
import { api, type Release } from '../api'
import { Glyph } from '../icons'
import { ListenedDialog } from '../ListenedDialog'
import {
  heldNames,
  releaseDate,
  useChange,
  whileCoversPend,
} from '../releases'
import { StoreLink, under } from '../sites'
import { albumSorts as sorts, SortPill } from '../SortPill'
import { Tracking, useBuiltins } from '../tracking'
import { Empty, ErrorNote, Loading, plural, useTitle } from '../ui'
import { Removed, useRemoved } from '../undo'

export type WishlistSearch = { sort?: string }

const names = new Intl.Collator(undefined, { sensitivity: 'base', numeric: true })
/** The same four orders as the collection. Releases with no date go last. */
export const wishlistOrders: Record<string, (a: Release, b: Release) => number> = {
  artist: (a, b) =>
    names.compare(a.artist_sort, b.artist_sort) ||
    (a.date ?? '9999').localeCompare(b.date ?? '9999') ||
    names.compare(a.title, b.title),
  title: (a, b) => names.compare(a.title, b.title),
  year: (a, b) => (b.date ?? '').localeCompare(a.date ?? '') || names.compare(a.title, b.title),
  added: (a, b) => (b.wished_at ?? '').localeCompare(a.wished_at ?? ''),
}

export function Wishlist() {
  useTitle('Wishlist')
  const search: WishlistSearch = useSearch({ from: '/wishlist' })
  const navigate = useNavigate({ from: '/wishlist' })
  const sort = search.sort ?? 'year'
  const query = useQuery({
    queryKey: ['wishlist'],
    queryFn: () => api<Release[]>('/releases/wishlist'),
    refetchInterval: (q) => whileCoversPend(q.state.data),
  })
  const { list, gone, heightOf, remember } = useRemoved(query.data)
  list?.sort(wishlistOrders[sort] ?? wishlistOrders.year)
  return (
    <>
      <header className="toolbar">
        <h1>Wishlist</h1>
        {query.data && <p className="quiet">{plural(query.data.length, 'release')}</p>}
        <div className="tools">
          <SortPill
            options={sorts}
            value={sort}
            onChange={(sort) => void navigate({ search: { sort }, replace: true })}
          />
        </div>
      </header>
      <ErrorNote error={query.error} />
      {query.isPending && <Loading />}
      {list?.length === 0 && (
        <Empty title="Nothing wishlisted">
          <p>Add a release from New releases or an artist’s page.</p>
        </Empty>
      )}
      <ul className="wishes">
        {list?.map((r) =>
          gone(r) ? (
            <Removed
              key={r.id}
              id={r.id}
              height={heightOf(r)}
              what={`Removed ${r.title} from your wishlist.`}
              restore={{ wishlisted: true }}
            />
          ) : (
            <Wish
              key={r.id}
              release={r}
              sort={sort}
              onRemove={(button) => remember(r, button)}
            />
          ),
        )}
      </ul>
    </>
  )
}

/** One release wanted: what it is, what you can say about it, and where to get it. */
function Wish({
  release,
  sort,
  onRemove,
}: {
  release: Release
  sort: string
  onRemove: (button: HTMLElement) => void
}) {
  const { listened } = useBuiltins()
  const change = useChange()
  const [hearing, setHearing] = useState(false)
  const file = (status: number) => {
    if (status === listened) setHearing(true)
    else change.mutate({ id: release.id, status_id: status })
  }
  const owned =
    release.album_id !== null ? 'In your collection' : release.held && heldNames[release.held]
  const title = {
    to: '/releases/$id',
    params: { id: release.id },
    state: { crate: { list: 'wishlist', sort } },
  } as const

  return (
    <li className="box">
      <div className="wish">
        <Link {...title} className="wish-cover" tabIndex={-1} aria-hidden="true">
          <Sleeve album={release} size={250} />
        </Link>
        <div className="wish-what">
          <h2>
            <Link {...title}>{release.title}</Link>
          </h2>
          <p>{release.artist}</p>
          <p className="wish-fact">
            <Glyph name="date" />
            {releaseDate(release.date)}
          </p>
          {owned && (
            <p className="wish-fact">
              <Glyph name="media" />
              {owned}
            </p>
          )}
        </div>
        <div className="wish-mine side">
          <Tracking
            release={release}
            pending={change.isPending}
            onStatus={file}
            onStop={() => change.mutate({ id: release.id, tracked: false })}
          />
          <button
            className="side-row wished"
            disabled={change.isPending}
            onClick={(e) => {
              onRemove(e.currentTarget)
              change.mutate({ id: release.id, wishlisted: false })
            }}
          >
            <Glyph name="wish" />
            <span className="side-name">Remove from wishlist</span>
          </button>
          <ErrorNote error={change.error} />
        </div>
        <ul className="wish-stores" aria-label="Where to find it">
          {release.buy?.map((b) => (
            <StoreLink key={b.store} site={b.store} href={b.url} note={under[b.to]} />
          ))}
          <StoreLink site="MusicBrainz" href={`https://musicbrainz.org/release-group/${release.id}`} />
        </ul>
      </div>
      {hearing && listened !== undefined && (
        <ListenedDialog release={release} status={listened} onClose={() => setHearing(false)} />
      )}
    </li>
  )
}
