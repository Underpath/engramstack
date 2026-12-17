import { useQuery } from '@tanstack/react-query'
import { Link, useNavigate, useSearch } from '@tanstack/react-router'
import { Sleeve } from '../AlbumGrid'
import { api, type Upgradable } from '../api'
import { Glyph } from '../icons'
import { useChange } from '../releases'
import { StoreLink, under } from '../sites'
import { loosely } from '../fold'
import { SortPill } from '../SortPill'
import { Empty, ErrorNote, Loading, plural, useTitle } from '../ui'
import { Removed, useRemoved } from '../undo'

export type UpgradesSearch = { sort?: string; q?: string }

const sorts = [
  ['gain', 'Most new tracks'],
  ['artist', 'Artist'],
  ['title', 'Title'],
  ['year', 'Newest release'],
] as const

const names = new Intl.Collator(undefined, { sensitivity: 'base', numeric: true })
const gain = (u: Upgradable) => u.editions[0]?.tracks.length ?? 0
const byArtist = (a: Upgradable, b: Upgradable) =>
  names.compare(a.artist_sort, b.artist_sort) ||
  (a.date ?? '9999').localeCompare(b.date ?? '9999') ||
  names.compare(a.title, b.title)
export const upgradeOrders: Record<string, (a: Upgradable, b: Upgradable) => number> = {
  gain: (a, b) => gain(b) - gain(a) || byArtist(a, b),
  artist: byArtist,
  title: (a, b) => names.compare(a.title, b.title),
  year: (a, b) => (b.date ?? '').localeCompare(a.date ?? '') || names.compare(a.title, b.title),
}

export function UpgradesPage() {
  useTitle('Upgrades')
  const search: UpgradesSearch = useSearch({ from: '/upgrades' })
  const navigate = useNavigate({ from: '/upgrades' })
  const sort = search.sort ?? 'gain'
  const text = search.q ?? ''
  const filter = (q: string) =>
    void navigate({ search: { sort: search.sort, q: q || undefined }, replace: true })
  const query = useQuery({
    queryKey: ['upgradable'],
    queryFn: () => api<Upgradable[]>('/releases/upgrades'),
  })
  const { list, gone, heightOf, remember } = useRemoved(query.data)
  list?.sort(upgradeOrders[sort] ?? upgradeOrders.gain)
  const shown = list?.filter((u) => loosely(`${u.title} ${u.artist}`, text))
  const total = query.data?.length ?? 0
  return (
    <>
      <header className="toolbar">
        <h1>Upgrades</h1>
        {query.data && (
          <p className="quiet" role="status">
            {text ? `${shown?.length ?? 0} of ${plural(total, 'album')}` : plural(total, 'album')}
          </p>
        )}
        <div className="tools">
          <input
            type="search"
            value={text}
            onChange={(e) => filter(e.target.value)}
            placeholder="Filter by album or artist"
            aria-label="Filter by album or artist"
          />
          <SortPill
            options={sorts}
            value={sort}
            onChange={(sort) => void navigate({ search: { sort, q: search.q }, replace: true })}
          />
        </div>
      </header>
      <ErrorNote error={query.error} />
      {query.isPending && <Loading />}
      {list?.length === 0 && (
        <Empty title="Nothing to suggest">
          <p>Albums with an official edition that has more tracks than yours appear here.</p>
        </Empty>
      )}
      {text && total > 0 && shown?.length === 0 && (
        <Empty title={`No album or artist matches “${text}”`}>
          <p>
            <button onClick={() => filter('')}>Clear filter</button>
          </p>
        </Empty>
      )}
      <ul className="wishes unfolding">
        {shown?.map((item) =>
          gone(item) ? (
            <Removed
              key={item.id}
              id={item.id}
              height={heightOf(item)}
              what={`No more editions of ${item.title} will be suggested.`}
              restore={{ upgrades: true }}
            />
          ) : (
            <Upgrade
              key={item.id}
              item={item}
              sort={sort}
              onRemove={(button) => remember(item, button)}
            />
          ),
        )}
      </ul>
    </>
  )
}

/** An album with an edition that has more tracks: what the biggest one adds, and where to get it. */
function Upgrade({
  item,
  sort,
  onRemove,
}: {
  item: Upgradable
  sort: string
  onRemove: (button: HTMLElement) => void
}) {
  const change = useChange()
  const [best] = item.editions
  if (!best) return null
  const album =
    item.album_id === null
      ? undefined
      : ({
          to: '/albums/$id',
          params: { id: String(item.album_id) },
          state: { crate: { list: 'upgrades', sort } },
        } as const)

  return (
    <li className="box">
      <div className="wish">
        <div className="wish-cover">
          {album ? (
            <Link {...album} tabIndex={-1} aria-hidden="true">
              <Sleeve album={item} size={250} />
            </Link>
          ) : (
            <Sleeve album={item} size={250} />
          )}
        </div>
        <div className="wish-what">
          <h2>{album ? <Link {...album}>{item.title}</Link> : item.title}</h2>
          <p>{item.artist}</p>
          <p className="wish-fact gain">
            <Glyph name="more" />
            {plural(best.tracks.length, 'track')}
          </p>
        </div>
        <div className="wish-mine side">
          <details>
            <summary className="side-row">
              <Glyph name="list" />
              <span className="side-name">What you’d get</span>
              <Glyph name="open" />
            </summary>
            <ol className="added">
              {best.tracks.map((track, i) => (
                <li key={i}>{track}</li>
              ))}
            </ol>
          </details>
          <button
            className="side-row"
            disabled={change.isPending}
            aria-label={`Stop suggesting editions of ${item.title}`}
            onClick={(e) => {
              onRemove(e.currentTarget)
              change.mutate({ id: item.id, upgrades: false })
            }}
          >
            <Glyph name="stop" />
            <span className="side-name">Not interested</span>
          </button>
          <ErrorNote error={change.error} />
        </div>
        <ul className="wish-stores" aria-label="Where to find it">
          {item.buy?.map((b) => (
            <StoreLink key={b.store} site={b.store} href={b.url} note={under[b.to]} />
          ))}
        </ul>
      </div>
    </li>
  )
}
