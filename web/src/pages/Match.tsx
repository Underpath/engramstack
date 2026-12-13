import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { useEffect, useRef, useState } from 'react'
import { Sleeve } from '../AlbumGrid'
import { api, type Candidate, type Match, type Unsettled } from '../api'
import { useMatching } from '../queries'
import { Empty, ErrorNote, Loading, plural, useTitle } from '../ui'

const releaseLink = (id: string) => `https://musicbrainz.org/release/${id}`

type Decision = { action: 'use'; release: string } | { action: 'retry' } | { action: 'reject' }

function useDecide(albumId: number) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (decision: Decision) => api(`/albums/${albumId}/match`, 'POST', decision),
    onSuccess: () =>
      Promise.all(
        ['match', 'matching', 'unsettled', 'album'].map((key) =>
          client.invalidateQueries({ queryKey: [key] }),
        ),
      ),
  })
}

/** What tells editions apart. */
const facts = (c: Candidate) =>
  [c.date, c.country, c.format, plural(c.tracks, 'track'), c.disambiguation]
    .filter(Boolean)
    .join(', ')

function Releases({
  releases,
  chosen,
  verb,
  onUse,
  busy,
}: {
  releases: Candidate[]
  chosen?: string | null
  verb: string
  onUse: (id: string) => void
  busy: boolean
}) {
  return (
    <ul className="releases">
      {releases.map((r) => (
        <li key={r.release_id}>
          <span>
            <a href={releaseLink(r.release_id)} target="_blank" rel="noreferrer">
              {r.title}
            </a>
            {r.artist && ` by ${r.artist}`}
            <small>{facts(r)}</small>
          </span>
          {r.release_id === chosen ? (
            <span className="badge">Yours</span>
          ) : (
            <button onClick={() => onUse(r.release_id)} disabled={busy}>
              {verb}
            </button>
          )}
        </li>
      ))}
    </ul>
  )
}

/** Searching for the right release, pasting one, or saying there is none. */
function Correct({ album }: { album: { id: number; title: string; artist: string } }) {
  const decide = useDecide(album.id)
  const [terms, setTerms] = useState<{ title: string; artist: string }>()
  const search = useQuery({
    queryKey: ['match-search', album.id, terms],
    queryFn: () =>
      api<Candidate[]>(`/albums/${album.id}/match/search?${new URLSearchParams(terms)}`),
    enabled: !!terms,
  })
  const use = (release: string) => decide.mutate({ action: 'use', release })
  return (
    <div className="correct">
      <form
        className="inline-form"
        onSubmit={(e) => {
          e.preventDefault()
          const form = new FormData(e.currentTarget)
          setTerms({ title: String(form.get('title')), artist: String(form.get('artist')) })
        }}
      >
        <label>
          Title
          <input name="title" defaultValue={album.title} required />
        </label>
        <label>
          Artist
          <input name="artist" defaultValue={album.artist} />
        </label>
        <button className="primary">Search MusicBrainz</button>
      </form>
      {search.isFetching && <p className="quiet">Searching</p>}
      <ErrorNote error={search.error} />
      {search.data?.length === 0 && <p>Nothing found. Try fewer words.</p>}
      {search.data && <Releases releases={search.data} verb="Use this" onUse={use} busy={decide.isPending} />}
      <form
        className="inline-form"
        onSubmit={(e) => {
          e.preventDefault()
          use(String(new FormData(e.currentTarget).get('release')))
        }}
      >
        <label>
          Or paste a release address from musicbrainz.org
          <input name="release" required />
        </label>
        <button className="primary">Use this release</button>
      </form>
      <ErrorNote error={decide.error} />
      <div className="actions">
        <button onClick={() => decide.mutate({ action: 'retry' })} disabled={decide.isPending}>
          Match again from the files
        </button>
        <button onClick={() => decide.mutate({ action: 'reject' })} disabled={decide.isPending}>
          It isn’t on MusicBrainz
        </button>
      </div>
    </div>
  )
}

const matchedHow = {
  tags: 'Matched from tags',
  search: 'Matched by search',
  manual: 'Chosen by you',
}

/** Why there is no release to show. */
function describe(match: Match) {
  if (match.state === 'rejected') return 'Marked as not being on MusicBrainz.'
  if (match.state === 'review') return 'Not sure which release this is. Choose one below.'
  if (match.state === 'unmatched') return 'Nothing suitable was found.'
  return match.enabled ? 'Waiting to be matched.' : 'Matching is off.'
}

/** Which release an album is, how that was decided, and the means to change it. */
export function AlbumMatch({ album }: { album: { id: number; title: string; artist: string } }) {
  const [fixing, setFixing] = useState(false)
  const decide = useDecide(album.id)
  const client = useQueryClient()
  const query = useQuery({
    queryKey: ['match', album.id],
    queryFn: () => api<Match>(`/albums/${album.id}/match`),
    refetchInterval: (q) =>
      q.state.data?.enabled && q.state.data.state === 'pending' ? 1500 : false,
  })
  const state = query.data?.state
  const previous = useRef(state)
  useEffect(() => {
    // A finished match can change the cover, composers and release type.
    if (previous.current === 'pending' && state && state !== 'pending') {
      client.invalidateQueries({ queryKey: ['album', String(album.id)] })
    }
    previous.current = state
  }, [state, album.id, client])

  const match = query.data
  if (!match) return <ErrorNote error={query.error} />
  // Which edition it is shows only when changing it, the current one first.
  const editions = [...match.editions].sort(
    (a, b) => Number(b.release_id === match.release_id) - Number(a.release_id === match.release_id),
  )
  return (
    <section className="musicbrainz">
      <h3>Release</h3>
      {match.state === 'matched' ? (
        <span className="badge">{matchedHow[match.source ?? 'search']}</span>
      ) : (
        <p>{describe(match)}</p>
      )}
      {match.note && <p className="notice">{match.note}</p>}
      <ErrorNote error={decide.error} />
      {match.state === 'review' && match.candidates.length > 0 && (
        <Releases
          releases={match.candidates}
          verb="Use this"
          onUse={(release) => decide.mutate({ action: 'use', release })}
          busy={decide.isPending}
        />
      )}
      <button onClick={() => setFixing(!fixing)} aria-expanded={fixing}>
        {fixing ? 'Close' : 'Change the match'}
      </button>
      {fixing && editions.length > 0 && (
        <Releases
          releases={editions.map((e) => ({ ...e, artist: '' }))}
          chosen={match.release_id}
          verb="Mine is this one"
          onUse={(release) => decide.mutate({ action: 'use', release })}
          busy={decide.isPending}
        />
      )}
      {fixing && <Correct album={album} />}
    </section>
  )
}

function UnsettledAlbum({ album }: { album: Unsettled }) {
  const [searching, setSearching] = useState(false)
  const decide = useDecide(album.id)
  return (
    <li className="box unsettled">
      <Sleeve album={album} size={250} />
      <div>
        <h2>
          <Link to="/albums/$id" params={{ id: String(album.id) }}>
            {album.title}
          </Link>
        </h2>
        <p>{album.artist}</p>
        <p className="quiet">
          {plural(album.tracks, 'track')}
          {album.year && `, ${album.year}`}
          {album.folder && ` in ${album.folder}`}
        </p>
        {album.note && <p className="notice">{album.note}</p>}
        {album.candidates.length > 0 ? (
          <Releases
            releases={album.candidates}
            verb="Use this"
            onUse={(release) => decide.mutate({ action: 'use', release })}
            busy={decide.isPending}
          />
        ) : (
          <p>Nothing suitable was found.</p>
        )}
        <ErrorNote error={decide.error} />
        <div className="actions">
          <button onClick={() => setSearching(!searching)} aria-expanded={searching}>
            {searching ? 'Close' : 'Find it another way'}
          </button>
          <button onClick={() => decide.mutate({ action: 'reject' })} disabled={decide.isPending}>
            It isn’t on MusicBrainz
          </button>
        </div>
        {searching && <Correct album={album} />}
      </div>
    </li>
  )
}

export function Review() {
  useTitle('Review')
  const [pages, setPages] = useState([0])
  const status = useMatching()
  const total = status.data ? status.data.review + status.data.unmatched : 0
  return (
    <div className="review">
      <header className="toolbar">
        <h1>Review</h1>
        {total > 0 && <p className="quiet">{plural(total, 'album')} to settle</p>}
      </header>
      {pages.map((after, i) => (
        <UnsettledPage
          key={after}
          after={after}
          last={i === pages.length - 1}
          more={(next) => setPages([...pages, next])}
        />
      ))}
    </div>
  )
}

function UnsettledPage({
  after,
  last,
  more,
}: {
  after: number
  last: boolean
  more: (after: number) => void
}) {
  const query = useQuery({
    queryKey: ['unsettled', after],
    queryFn: () => api<Unsettled[]>(`/matching/attention?after=${after}`),
  })
  if (query.error) return <ErrorNote error={query.error} />
  if (!query.data) return <Loading />
  if (query.data.length === 0 && after === 0) return (
      <Empty title="Nothing to review">
        <p>Albums that MusicBrainz could not match with certainty show up here.</p>
      </Empty>
    )
  return (
    <>
      <ul className="unsettled-list">
        {query.data.map((a) => (
          <UnsettledAlbum key={a.id} album={a} />
        ))}
      </ul>
      {last && query.data.length === 20 && (
        <button onClick={() => more(query.data.at(-1)!.id)}>Show more</button>
      )}
    </>
  )
}
