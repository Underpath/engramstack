import { useQuery } from '@tanstack/react-query'
import { Link, useNavigate, useSearch } from '@tanstack/react-router'
import { useRef, useState } from 'react'
import { AlbumGrid, useAlbums, type AlbumFilter } from '../AlbumGrid'
import { api, type AlbumPage } from '../api'
import { isScanning, useLibraries, useSession } from '../queries'
import { useStatuses } from '../releases'
import { albumSorts, SortPill } from '../SortPill'
import { Empty, ErrorNote, Loading, plural, useDismiss, useTitle } from '../ui'

export type CollectionSearch = {
  sort?: string
  q?: string
  missing?: boolean
  /** Only what was added manually. */
  manual?: boolean
  /** "all" adds what was listened to, wanted or set aside but not owned; "aside" is only the last. */
  show?: 'all' | 'aside'
  type?: string
  status?: number
  wishlisted?: boolean
  from?: number
  to?: number
  /** The letter jumped to. */
  at?: string
}

/** What the collection is narrowed to, apart from the letter jumped to. */
export const collectionFilter = (search: CollectionSearch): AlbumFilter => ({
  sort: search.sort ?? 'artist',
  q: search.q,
  missing: search.missing,
  type: search.type,
  status: search.status,
  wishlisted: search.wishlisted,
  manual: search.manual,
  show: search.show,
  year_from: search.from,
  year_to: search.to,
})

export function Collection() {
  const search: CollectionSearch = useSearch({ from: '/' })
  const navigate = useNavigate({ from: '/' })
  const set = (patch: CollectionSearch) =>
    navigate({ search: (old: CollectionSearch) => ({ ...old, ...patch }), replace: true })

  const sort = search.sort ?? 'artist'
  const query = useAlbums({ ...collectionFilter(search), from: search.at })
  const source = { list: 'collection', search } as const
  const statuses = useStatuses()
  const narrowed = [
    search.type,
    search.status,
    search.wishlisted,
    search.from,
    search.to,
    search.missing,
    search.manual,
    search.show,
  ].filter(Boolean).length
  const [filtering, setFiltering] = useState(false)
  const menu = useRef<HTMLDivElement>(null)
  const gone = useQuery({
    queryKey: ['albums', 'any-gone'],
    queryFn: () => api<AlbumPage>('/albums?sort=artist&missing=true&limit=1'),
    enabled: filtering,
  })
  useDismiss(filtering, menu, () => {
    // Leaving a year box is what applies it, so leave it before it goes.
    if (menu.current?.contains(document.activeElement)) (document.activeElement as HTMLElement).blur()
    setFiltering(false)
  })
  const year = (key: 'from' | 'to', label: string) => (
    <input
      key={search[key] ?? ''}
      type="number"
      className="year"
      aria-label={label}
      placeholder={key === 'from' ? 'From' : 'To'}
      min={1900}
      max={2100}
      defaultValue={search[key] ?? ''}
      onBlur={(e) => set({ [key]: Number(e.target.value) || undefined, at: undefined })}
      onKeyDown={(e) => e.key === 'Enter' && e.currentTarget.blur()}
    />
  )
  const chip = (label: string, on: boolean, patch: CollectionSearch) => (
    <button key={label} aria-pressed={on} onClick={() => set({ ...patch, at: undefined })}>
      {label}
    </button>
  )
  const toggle = (key: 'wishlisted' | 'missing' | 'manual', label: string) => (
    <label className="switch">
      <input
        type="checkbox"
        checked={search[key] ?? false}
        onChange={(e) =>
          set({
            ...(e.target.checked && key === 'missing' && { manual: undefined }),
            ...(e.target.checked && key === 'manual' && { missing: undefined }),
            [key]: e.target.checked || undefined,
            at: undefined,
          })
        }
      />
      {label}
    </label>
  )
  const libraries = useLibraries()
  const user = useSession().data?.user
  useTitle(search.missing ? 'Files no longer found' : 'Collection')
  const total = query.data?.pages[0]?.total
  const letters = query.data?.pages[0]?.letters ?? []
  const scanning = libraries.data?.filter(isScanning) ?? []
  const mine = libraries.data?.filter((l) => user && l.members.includes(user.id)) ?? []

  return (
    <>
      <header className="toolbar">
        <h1>{search.missing ? 'Files no longer found' : 'Collection'}</h1>
        {total !== undefined && <p className="quiet">{plural(total, 'album')}</p>}
        <div className="tools">
          {(letters.length > 1 || search.at) && (
            <nav className="letters" aria-label="Jump to a letter">
              <button aria-pressed={!search.at} onClick={() => set({ at: undefined })}>
                All
              </button>
              {letters.map((letter) => (
                <button
                  key={letter}
                  aria-pressed={search.at === letter}
                  onClick={() => set({ at: letter })}
                >
                  {letter}
                </button>
              ))}
            </nav>
          )}
          <SortPill
            options={albumSorts}
            value={sort} onChange={(sort) => set({ sort, at: undefined })} />
          <div className="filter-menu" ref={menu}>
            <button
              className="pill"
              aria-expanded={filtering}
              onClick={() => setFiltering(!filtering)}
            >
              <svg viewBox="0 0 16 16" aria-hidden="true">
                <path d="M2 4.5h12M4.5 8h7M6.5 11.5h3" />
              </svg>
              Filters
              {narrowed > 0 && <span className="count num">{narrowed}</span>}
            </button>
            {filtering && (
              <div className="filter-panel" role="group" aria-label="Filters">
                <fieldset>
                  <legend>Show</legend>
                  <div className="choices">
                    {chip('Collection', !search.show, { show: undefined })}
                    {chip('Everything', search.show === 'all', { show: 'all' })}
                    {chip('Set aside', search.show === 'aside', { show: 'aside' })}
                  </div>
                </fieldset>
                <fieldset>
                  <legend>Type</legend>
                  <div className="choices">
                    {chip('Any', !search.type, { type: undefined })}
                    {chip('Album', search.type === 'album', { type: 'album' })}
                    {chip('EP', search.type === 'ep', { type: 'ep' })}
                    {chip('Single', search.type === 'single', { type: 'single' })}
                  </div>
                </fieldset>
                <fieldset>
                  <legend>Status</legend>
                  <div className="choices">
                    {chip('Any', !search.status, { status: undefined })}
                    {statuses.data?.map((s) =>
                      chip(s.name, search.status === s.id, { status: s.id }),
                    )}
                  </div>
                </fieldset>
                <fieldset>
                  <legend>Year</legend>
                  <div className="years">
                    {year('from', 'From year')}
                    <span className="quiet">to</span>
                    {year('to', 'To year')}
                  </div>
                </fieldset>
                <div className="toggles">
                  {toggle('wishlisted', 'Wishlisted')}
                  {/* Only offered when some album's files have gone, or to turn it back off. */}
                  {(search.missing || !!gone.data?.total) &&
                    toggle('missing', 'Files no longer found')}
                  {toggle('manual', 'Added manually only')}
                </div>
                {narrowed > 0 && (
                  <div className="filter-foot">
                    <button
                      onClick={() =>
                        set({
                          type: undefined,
                          status: undefined,
                          wishlisted: undefined,
                          from: undefined,
                          to: undefined,
                          missing: undefined,
                          manual: undefined,
                          show: undefined,
                          at: undefined,
                        })
                      }
                    >
                      Clear filters
                    </button>
                  </div>
                )}
              </div>
            )}
          </div>
        </div>
      </header>
      {search.q && (
        <p className="matching">
          Matching “{search.q}”{' '}
          <button onClick={() => set({ q: undefined, at: undefined })}>Show everything</button>
        </p>
      )}
      <ErrorNote error={query.error} />
      {query.isPending && <Loading />}
      {total === 0 &&
        (search.manual && narrowed === 1 && !search.q ? (
          <Empty title="Nothing added manually">
            <p>
              To add something you own on vinyl, CD or the like, open it from its artist’s page and
              choose its Media.
            </p>
          </Empty>
        ) : search.q || narrowed > 0 ? (
          <Empty title="Nothing matches">
            <p>Try a shorter search, or clear the filters.</p>
          </Empty>
        ) : mine.length === 0 ? (
          <Empty title="No music folders yet">
            {user?.is_admin ? (
              <p>
                <Link to="/settings">Add a library</Link> and choose who it belongs to.
              </p>
            ) : (
              <p>Ask your admin to add you to a library.</p>
            )}
          </Empty>
        ) : (
          <Empty title={scanning.length ? 'Reading your music' : 'No albums found'}>
            {!scanning.length && (
              <p>
                Check the folder has audio files, or see <Link to="/settings">the scan report</Link>.
              </p>
            )}
          </Empty>
        ))}
      <AlbumGrid query={query} source={source} dividers={sort !== 'added'} />
    </>
  )
}
