import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link, useNavigate, useParams, useSearch } from '@tanstack/react-router'
import { Fragment, useEffect, useState, type ReactNode } from 'react'
import { AlbumGrid, Sleeve, useAlbums } from '../AlbumGrid'
import {
  api,
  type Artist,
  type ArtistAbout,
  type ArtistNames,
  type ArtistPageData,
  type Prefs,
} from '../api'
import { PrefsFields } from '../prefs'
import {
  heldNames,
  ReleaseCard,
  releaseDate,
  releaseKind,
  useStatuses,
  whileCoversPend,
} from '../releases'
import { Glyph } from '../icons'
import { lands, SiteRow } from '../sites'
import { FittedTitle } from './Album'
import { CoverTrack } from '../tracking'
import { Clearable, Empty, ErrorNote, Loading, plural, PageError, useTitle } from '../ui'
import { loosely } from '../fold'
import { ShowMenu } from '../ShowMenu'

/** The views of the artists list. The first is the usual one. */
export const artistViews = ['', 'following', 'all', 'unfollowed', 'aside'] as const

export type ArtistsSearch = { show?: (typeof artistViews)[number] }

const nothingIn: Record<string, string> = {
  '': 'No artists yet',
  following: 'No followed artists yet',
  all: 'No artists yet',
  unfollowed: 'No artists you have stopped following',
  aside: 'No artists set aside',
}

export function Artists(): ReactNode {
  useTitle('Artists')
  const search: ArtistsSearch = useSearch({ from: '/artists' })
  const show = search.show ?? ''
  const navigate = useNavigate({ from: '/artists' })
  const setShow = (show: string) =>
    void navigate({ search: { show: (show || undefined) as ArtistsSearch['show'] }, replace: true })
  const query = useQuery({
    queryKey: ['artists', show],
    queryFn: () => api<Artist[]>(`/artists${show ? `?show=${show}` : ''}`),
    // Photos arrive one by one after a scan or an addition.
    refetchInterval: (q) => (q.state.data?.some((a) => a.pending) ? 4000 : false),
  })
  const [text, setText] = useState('')
  const shown = query.data?.filter((a) => loosely(a.name, text)) ?? []
  return (
    <>
      <header className="toolbar">
        <h1>Artists</h1>
        {query.data && <p className="quiet">{plural(query.data.length, 'artist')}</p>}
        <div className="tools">
          <Clearable
            value={text}
            onValue={setText}
            placeholder="Filter by name"
            aria-label="Filter artists by name"
          />
          <ShowMenu
            label="Show"
            options={[
              ['', 'Collection', 'Artists you own music by'],
              ['following', 'Following', 'Artists you follow, including ones you added by name'],
              ['all', 'Everything', 'Plus those you only listened to, wished for or set aside'],
              ['unfollowed', 'Not followed', 'Artists you own music by or added, and stopped following'],
              ['aside', 'Set aside', 'Artists you listened to and set aside'],
            ]}
            value={show}
            onChange={setShow}
          />
          <Link to="/artists/add" className="pill action">
            <svg viewBox="0 0 16 16" aria-hidden="true">
              <path d="M8 3v10M3 8h10" />
            </svg>
            Add artist
          </Link>
        </div>
      </header>
      <ErrorNote error={query.error} />
      {query.isPending && <Loading />}
      {query.data && shown.length === 0 && (
        <Empty title={text.trim() ? 'No artist by that name' : nothingIn[show]} />
      )}
      <ul className="shelf">
        {shown.map((a) => (
          <li key={a.id}>
            <Link
              to="/artists/$id"
              params={{ id: String(a.id) }}
              state={{ crate: { list: 'artists', text, show } }}
              className="card"
            >
              <Sleeve album={{ title: a.name, cover_id: a.image_id }} />
              <span className="card-title" title={a.name}>
                {a.name}
              </span>
              <span className="card-sub">
                {a.albums > 0 ? plural(a.albums, 'album') : a.followed ? 'Following' : 'Not followed'}
              </span>
            </Link>
          </li>
        ))}
      </ul>
    </>
  )
}

const countries = new Intl.DisplayNames(undefined, { type: 'region' })

function country(code: string) {
  // MusicBrainz also uses its own codes, such as XE for Europe, which have no name here.
  return /^[A-WYZ][A-Z]$/.test(code) && code !== 'XE' ? countries.of(code) : undefined
}

/** "Group, United Kingdom, active since 1991", from whatever MusicBrainz knows. */
export function facts(
  a: Pick<ArtistAbout, 'kind' | 'country' | 'began' | 'ended' | 'disbanded'>,
) {
  const from = a.country && country(a.country)
  const who = [a.kind, from].filter(Boolean).join(', ')
  const began = a.began?.slice(0, 4)
  const ended = a.ended?.slice(0, 4)
  const solo = a.kind === 'Person' || a.kind === 'Character'
  let span: string | undefined
  if (a.disbanded) {
    const word = solo ? 'died' : 'ended'
    span = ended ? `${word} ${ended}` : `no longer active`
    if (began) span = `${solo ? 'born' : 'formed'} ${began}, ${span}`
  } else if (began) {
    span = solo ? `born ${began}` : `active since ${began}`
  }
  return [who, span].filter(Boolean).join(', ')
}

/** Where from, whether still going, and since when: a line each on the artist's own page. */
function About({ artist }: { artist: ArtistAbout }) {
  const from = artist.country && country(artist.country)
  const solo = artist.kind === 'Person' || artist.kind === 'Character'
  const began = artist.began?.slice(0, 4)
  const ended = artist.ended?.slice(0, 4)
  // Nothing at all from MusicBrainz is not the same as still going.
  const known = artist.kind || artist.country || artist.began || artist.disbanded
  let status = 'Active'
  if (artist.disbanded) {
    if (solo) status = ended ? `Died ${ended}` : 'Died'
    else status = ended ? `Split up in ${ended}` : 'Split up'
  }
  const lines = [
    ['web', from],
    ['status', known ? status : undefined],
    ['flag', began && `${solo ? 'Born' : 'Formed'} ${began}`],
  ] as const
  return lines.map(
    ([icon, text]) =>
      text && (
        <li key={icon} className="side-row">
          <Glyph name={icon} />
          <span className="side-name">{text}</span>
        </li>
      ),
  )
}

// The kinds of MusicBrainz link that are shown. Bandcamp is among the places to buy, which the
// server puts together.
const otherLinks = [
  ['songkick', 'Songkick', 'tour', 'Songkick tour dates'],
  ['bandsintown', 'Bandsintown', 'tour', 'Bandsintown tour dates'],
  ['official homepage', 'Official site', 'web', 'Official site'],
  ['discogs', 'Discogs', 'disc', 'Discogs'],
  ['wikidata', 'Wikidata', 'web', 'Wikidata'],
  ['last.fm', 'Last.fm', 'listen', 'Last.fm'],
] as const

/** Saves what is particular to one artist. */
function useArtistPrefs(id: number) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (overrides: Partial<Prefs>) =>
      api(`/artists/${id}/preferences`, 'PUT', overrides),
    onSuccess: () => {
      for (const key of ['artist', 'artists', 'new']) client.invalidateQueries({ queryKey: [key] })
    },
  })
}

function Follow({ page }: { page: ArtistPageData }) {
  const save = useArtistPrefs(page.artist.id)
  return (
    <li>
      <label className="side-row switch">
        <Glyph name="new" />
        <span className="side-name">Follow new releases</span>
        <input
          type="checkbox"
          role="switch"
          checked={page.prefs.follow}
          disabled={save.isPending}
          onChange={(e) => save.mutate({ ...page.overrides, follow: e.target.checked })}
        />
      </label>
      <ErrorNote error={save.error} />
    </li>
  )
}

const ago = new Intl.RelativeTimeFormat('en', { numeric: 'auto' })

/** "2 days ago", in the largest unit that has passed. */
function since(at: string) {
  const minutes = Math.floor((Date.now() - new Date(at).getTime()) / 60_000)
  if (minutes < 1) return 'just now'
  if (minutes < 60) return ago.format(-minutes, 'minute')
  if (minutes < 60 * 24) return ago.format(-Math.floor(minutes / 60), 'hour')
  return ago.format(-Math.floor(minutes / (60 * 24)), 'day')
}

/** When the artist was last read from MusicBrainz, and a way to read them again now. */
function Metadata({ artist }: { artist: ArtistAbout }) {
  const client = useQueryClient()
  const refresh = useMutation({
    mutationFn: () => api(`/artists/${artist.id}/refresh`, 'POST'),
    onSuccess: () => client.invalidateQueries({ queryKey: ['artist'] }),
  })
  const busy = refresh.isPending || artist.refreshing
  return (
    <fieldset>
      <legend>Metadata</legend>
      <p className="quiet">
        {busy
          ? 'Updating from MusicBrainz…'
          : artist.fetched_at
            ? `Last updated ${since(artist.fetched_at)}`
            : 'Not updated yet'}
      </p>
      <button type="button" disabled={busy} onClick={() => refresh.mutate()}>
        {busy ? 'Refreshing' : 'Refresh now'}
      </button>
      <ErrorNote error={refresh.error} />
    </fieldset>
  )
}

/** Which of the names an artist goes by is shown: the newest album's, or one kept. */
function ArtistName({ id, names }: { id: number; names: ArtistNames }) {
  const client = useQueryClient()
  const save = useMutation({
    mutationFn: (name: string | null) => api(`/artists/${id}/name`, 'PUT', { name }),
    // The name is on every list and every album, so everything is read again.
    onSuccess: () => client.invalidateQueries(),
  })
  const { choice, options } = names
  // With one name there is nothing to choose.
  if (options.length < 2) return null
  // Two names get a button: the one MusicBrainz uses, then the one on most albums that is not
  // already there, then the other names MusicBrainz lists. The rest are in the dropdown.
  const byUse = [...options].sort((a, b) => b.albums - a.albums)
  const ranked = [
    ...options.filter((o) => o.official),
    ...byUse.filter((o) => !o.official && o.albums > 0),
    ...options.filter((o) => !o.official && o.albums === 0),
  ]
  const buttons = ranked.slice(0, 2)
  const more = options.filter((o) => !buttons.includes(o))
  const fromMore = more.some((o) => o.name === choice)
  return (
    <fieldset>
      <legend>Artist’s name</legend>
      <div className="next-choices">
        <button
          type="button"
          aria-pressed={choice === null}
          disabled={save.isPending}
          onClick={() => save.mutate(null)}
        >
          From latest album
        </button>
        {buttons.map((o) => (
          <button
            key={o.name}
            type="button"
            aria-pressed={choice === o.name}
            disabled={save.isPending}
            onClick={() => save.mutate(o.name)}
          >
            {o.name}
          </button>
        ))}
        {more.length > 0 && (
          <select
            aria-label="More names"
            className={fromMore ? 'on' : undefined}
            value={fromMore ? (choice ?? '') : ''}
            disabled={save.isPending}
            onChange={(e) => save.mutate(e.target.value)}
          >
            <option value="" disabled>
              More names ({more.length})
            </option>
            {more.map((o) => (
              <option key={o.name} value={o.name}>
                {o.name}
              </option>
            ))}
          </select>
        )}
      </div>
      <ErrorNote error={save.error} />
    </fieldset>
  )
}

function ArtistSettings({ page }: { page: ArtistPageData }) {
  const save = useArtistPrefs(page.artist.id)
  const own = Object.keys(page.overrides).length > 0
  return (
    <details className="box fold">
      <summary>Settings{own && ' (changed for this artist)'}</summary>
      <div className="fold-body artist-prefs">
        <ArtistName id={page.artist.id} names={page.names} />
        <PrefsFields
          value={page.prefs}
          onChange={(patch) => save.mutate({ ...page.overrides, ...patch })}
          followShown
        />
        {page.artist.mbid && <Metadata artist={page.artist} />}
        {own && (
          <fieldset>
            <legend>Reset settings</legend>
            <button type="button" disabled={save.isPending} onClick={() => save.mutate({})}>
              Change to my default settings
            </button>
          </fieldset>
        )}
        <ErrorNote error={save.error} />
      </div>
    </details>
  )
}

/** Undoes adding an artist who has nothing in the collection. */
function RemoveArtist({ id }: { id: number }) {
  const client = useQueryClient()
  const navigate = useNavigate()
  const remove = useMutation({
    mutationFn: () => api(`/artists/${id}`, 'DELETE'),
    onSuccess: () => {
      for (const key of ['artists', 'new']) client.invalidateQueries({ queryKey: [key] })
      navigate({ to: '/artists' })
    },
  })
  return (
    <li>
      <button className="side-row" disabled={remove.isPending} onClick={() => remove.mutate()}>
        <Glyph name="person" />
        <span className="side-name">Remove artist</span>
      </button>
      <ErrorNote error={remove.error} />
    </li>
  )
}

export function ArtistPage(): ReactNode {
  const { id } = useParams({ from: '/artists/$id' })
  // How many releases to list, and what is being looked for among all of them.
  const [limit, setLimit] = useState<number>()
  const [find, setFind] = useState('')
  const [word, setWord] = useState('')
  useEffect(() => {
    const timer = setTimeout(() => setWord(find.trim()), 250)
    return () => clearTimeout(timer)
  }, [find])
  const page = useQuery({
    queryKey: ['artist', id, limit ?? null, word],
    queryFn: () => {
      const params = new URLSearchParams()
      if (limit) params.set('limit', String(limit))
      if (word) params.set('q', word)
      return api<ArtistPageData>(`/artists/${id}?${params}`)
    },
    placeholderData: keepPreviousData,
    refetchInterval: (q) => {
      const data = q.state.data
      // The discography is fetched in the background the first time.
      if (data?.artist.tracked && data.artist.mbid && !data.artist.fetched_at) return 4000
      if (data?.artist.refreshing) return 4000
      if (data?.artist.fetching) return 8000
      return whileCoversPend(data?.releases)
    },
  })
  const albums = useAlbums({ sort: 'year', artist_id: Number(id) })
  useTitle(page.data?.artist.name)
  const statuses = useStatuses()
  if (page.error) return <PageError error={page.error} />
  if (!page.data) return <Loading />
  const { artist, releases } = page.data
  const missing = releases.filter((r) => r.album_id === null && !r.held)
  const total = artist.release_count ?? 0
  const searching = word !== ''
  const owned = albums.data?.pages[0]?.total ?? 0
  const status = (statusId: number | null) => statuses.data?.find((s) => s.id === statusId)?.name
  const unlistened = statuses.data?.find((s) => s.builtin === 'unlistened')?.id
  // MusicBrainz often lists several of a kind; one of each is enough here.
  const others = otherLinks.flatMap(([type, site, icon, name]) => {
    const link = artist.links.find((l) => l.type === type)
    return link
      ? [
          <SiteRow key={type} site={site} icon={icon} href={link.url}>
            {name}
          </SiteRow>,
        ]
      : []
  })
  // Newest first, so the first one already out is the latest.
  const latest = releases.find((r) => r.date && !r.upcoming)
  return (
    <div className="album">
      <div className="album-aside">
        {artist.portrait_id && (
          <figure className="portrait">
            <Sleeve album={{ title: artist.name, cover_id: artist.portrait_id }} />
            <figcaption>
              <a href={artist.portrait_page ?? undefined} target="_blank" rel="noreferrer noopener">
                Picture from {artist.portrait_credit}
              </a>
            </figcaption>
          </figure>
        )}
        <div className="box side">
          <ul aria-label="About this artist">
            <About artist={artist} />
            <li className="side-row">
              <Glyph name="albums" />
              <span className="side-name">{plural(owned, 'album')} in your collection</span>
            </li>
            {latest && (
              <li className="side-row">
                <Glyph name="date" />
                <span className="side-name">Latest release {releaseDate(latest.date)}</span>
              </li>
            )}
          </ul>
          {(artist.tracked || (artist.added && owned === 0)) && (
            <ul aria-label="Your choices">
              {artist.tracked && <Follow page={page.data} />}
              {artist.added && albums.data && owned === 0 && <RemoveArtist id={artist.id} />}
            </ul>
          )}
          <ul aria-label="Elsewhere">
            {page.data.buy.map((b) => (
              <SiteRow key={b.store} site={b.store} href={b.url}>
                {b.store}
                {b.to === 'search' && lands.search}
              </SiteRow>
            ))}
            {artist.mbid && (
              <SiteRow
                site="MusicBrainz"
                icon="disc"
                href={`https://musicbrainz.org/artist/${artist.mbid}`}
              >
                MusicBrainz
              </SiteRow>
            )}
            {others}
          </ul>
        </div>
        {artist.tracked && <ArtistSettings page={page.data} />}
      </div>

      <div className="album-main">
        <header className="album-title">
          <FittedTitle text={artist.name} />
        </header>
        <div className="artist-releases">
      {owned > 0 && <h2 className="section-title">In your collection</h2>}
      <AlbumGrid
        query={albums}
        source={{ list: 'artist', artist: artist.id, name: artist.name, owned: true }}
        showArtist={false}
      />

      <section className="coming">
        <div className="coming-head">
          <h2>Not in your collection</h2>
          {artist.mbid && artist.tracked && artist.fetched_at && (
            <label className="find-release">
              <Glyph name="search" />
              <Clearable
                value={find}
                onValue={setFind}
                placeholder="Find a release"
                aria-label={`Find a release among all ${total.toLocaleString()}`}
              />
            </label>
          )}
        </div>
        {artist.mbid && artist.tracked && artist.fetching && (
          <p className="release-limit">
            <Glyph name="clock" />
            <span>
              Still fetching this artist’s releases from MusicBrainz, so some are missing. They
              appear here as it finishes.
            </span>
          </p>
        )}
        {artist.mbid && artist.tracked && searching && (
          <p className="release-line">
            {missing.length} of {total.toLocaleString()} releases match “{word}”.
          </p>
        )}
        {artist.mbid && artist.tracked && !searching && page.data.older > 0 && (
          <p className="release-limit">
            <Glyph name="info" />
            <span>
              Showing {page.data.limit === page.data.page_size ? 'the latest ' : ''}
              {missing.length} of {total.toLocaleString()} releases
              {page.data.limit === page.data.page_size ? '' : ', newest first'}.{' '}
              <a
                href={`https://musicbrainz.org/artist/${artist.mbid}`}
                target="_blank"
                rel="noreferrer noopener"
              >
                See them all on MusicBrainz
              </a>
            </span>
          </p>
        )}
        {!artist.mbid ? (
          <p className="quiet">
            Releases are listed once this name is linked to an artist on MusicBrainz.
          </p>
        ) : !artist.tracked ? (
          <p className="quiet">This artist is not followed.</p>
        ) : !artist.fetched_at ? (
          <p className="quiet">Waiting for MusicBrainz.</p>
        ) : missing.length === 0 ? (
          artist.fetching && !searching ? null : (
          <p className="quiet">
            {searching
              ? `None of this artist’s ${total.toLocaleString()} releases are called “${word}”. Releases in your collection are not searched here.`
              : 'Nothing, going by your release settings.'}
          </p>
          )
        ) : (
          <ul className="shelf">
            {missing.map((r, i) => (
              <Fragment key={r.id}>
                {!searching && i === page.data.page_size && (
                  <li className="release-break">
                    {r.date ? `Older, from ${r.date.slice(0, 4)} back` : 'Older'}
                  </li>
                )}
              <li className="held-card">
                <ReleaseCard
                  release={r}
                  mark={word}
                  marker={
                    r.set_aside
                      ? 'set-aside'
                      : r.wishlisted
                        ? 'wishlisted'
                        : r.status_id !== null && r.status_id === unlistened
                          ? 'unlistened'
                          : undefined
                  }
                  source={{ list: 'artist', artist: artist.id, name: artist.name, owned: false }}
                >
                  <span className="card-sub">
                    {releaseDate(r.date)}
                    {releaseKind(r) !== 'Album' && `, ${releaseKind(r)}`}
                  </span>
                  <span className="card-sub">
                    {[r.held && heldNames[r.held], status(r.status_id), r.wishlisted && 'Wishlisted', r.set_aside && 'Set aside']
                      .filter(Boolean)
                      .join(', ')}
                  </span>
                </ReleaseCard>
                <CoverTrack release={r} />
              </li>
              </Fragment>
            ))}
            {!searching && page.data.older > 0 && (
              <li>
                <button
                  className="older-tile"
                  disabled={page.isPlaceholderData}
                  onClick={() => setLimit(page.data.limit + page.data.page_size)}
                >
                  <b>{page.data.older.toLocaleString()} older</b>
                  <span>releases not shown yet</span>
                  <em>
                    Show {Math.min(page.data.older, page.data.page_size)} more <Glyph name="open" />
                  </em>
                </button>
              </li>
            )}
          </ul>
        )}
      </section>
        </div>
      </div>
    </div>
  )
}
