import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Link } from '@tanstack/react-router'
import { type ReactNode, useEffect, useRef, useState } from 'react'
import { Sleeve } from '../AlbumGrid'
import { api, type Candidate, type Match, type Release, type Track, type Unsettled } from '../api'
import { useMatching } from '../queries'
import { Empty, ErrorNote, Loading, plural, useTitle } from '../ui'

const releaseLink = (id: string) => `https://musicbrainz.org/release/${id}`

type Decision =
  | { action: 'use'; release: string }
  | { action: 'group'; release: string }
  | { action: 'retry' }
  | { action: 'reject' }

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
  have,
}: {
  /** How many songs the album has, to say what an edition with fewer would leave over. */
  have?: number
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
            {have !== undefined && r.tracks < have && (
              <small>
                Your other {plural(have - r.tracks, 'file')} would go to Extras, if all its tracks
                are there.
              </small>
            )}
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
function Correct({
  album,
  children,
}: {
  album: { id: number; title: string; artist: string }
  children?: ReactNode
}) {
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
          Or paste a release link from musicbrainz.org
          <input name="release" required />
        </label>
        <button className="primary">Use this edition</button>
      </form>
      <ErrorNote error={decide.error} />
      {children}
    </div>
  )
}

const Chevron = () => (
  <svg viewBox="0 0 18 18" aria-hidden="true">
    <path d="M7 4l5 5-5 5" />
  </svg>
)

/** What can be said about an album that is not matched to a release: which album it is, which
 * edition, or that MusicBrainz does not have it. */
function Settle({
  album,
  editions,
  current,
  group,
  summary,
  start = 'choose',
  onClose,
  heading,
  have,
}: {
  have?: number
  heading?: string
  album: { id: number; title: string; artist: string }
  /** Where to begin. Going back from there leaves, if there is somewhere to leave to. */
  start?: 'choose' | 'editions' | 'find'
  onClose?: () => void
  /** The editions of the album, or the likeliest ones. */
  editions: Candidate[]
  /** The edition the album is matched to now, if any. */
  current?: string | null
  /** The album is matched to a release group, whichever edition it is. */
  group?: string | null
  summary?: string
}) {
  const decide = useDecide(album.id)
  const [step, setStep] = useState<'choose' | 'confirm' | 'editions' | 'find'>(start)
  const best = editions[0]
  const busy = decide.isPending
  const leaves = step === start && !!onClose
  const goBack = () => (leaves ? onClose() : setStep('choose'))
  const back = (
    <button className="back" onClick={goBack}>
      {leaves ? 'Cancel' : 'Back'}
    </button>
  )
  const nothing = group || current
  return (
    <div className="settle">
      {step === 'choose' && (
        <>
          {heading && <h4>{heading}</h4>}
          {summary && <p className="quiet">{summary}</p>}
          <ul className="opts">
            {best && (
              <li>
                <button className={group && !current ? 'opt lead' : 'opt'} onClick={() => setStep('confirm')}>
                  <strong>
                    It’s this album
                    {group && !current && <span className="badge">Current</span>}
                  </strong>
                  <span className="d">
                    Count it as {best.title} and link the artist. No edition is recorded.
                  </span>
                  <Chevron />
                </button>
              </li>
            )}
            {editions.length > 0 && (
              <li>
                <button className={current ? 'opt lead' : 'opt'} onClick={() => setStep('editions')}>
                  <strong>
                    It’s one of the editions
                    {current && <span className="badge">Current</span>}
                  </strong>
                  <span className="d">Choose the edition that matches your files.</span>
                  <Chevron />
                </button>
              </li>
            )}
            <li>
              <button className="opt" onClick={() => decide.mutate({ action: 'reject' })} disabled={busy}>
                <strong>It’s not on MusicBrainz</strong>
                <span className="d">
                  Leave it unmatched. It stays in your collection, without a link, and moves out of
                  Review.
                </span>
                <Chevron />
              </button>
            </li>
          </ul>
          <ErrorNote error={decide.error} />
          <button className="back" onClick={() => setStep('find')}>
            Search for it, or paste an address
          </button>
          {nothing && (
            <button className="back" onClick={() => decide.mutate({ action: 'retry' })} disabled={busy}>
              Match again from the files
            </button>
          )}
          {onClose && <div className="foot">{back}</div>}
        </>
      )}
      {step === 'confirm' && best && (
        <div className="steps">
          <p>
            <strong>Count it as the album {best.title}?</strong>
          </p>
          <p>
            Your files will show as in your collection, and the artist will be linked to
            MusicBrainz. Without an edition it isn’t marked partial, and upgrades still compare
            your files with every official edition.
          </p>
          <ErrorNote error={decide.error} />
          <div className="actions">
            <button
              className="primary"
              autoFocus
              disabled={busy}
              onClick={() => decide.mutate({ action: 'group', release: best.release_id })}
            >
              Use this album
            </button>
            <button onClick={() => setStep('choose')}>Back</button>
          </div>
        </div>
      )}
      {step === 'editions' && (
        <div className="steps">
          <h4>Which edition is yours?</h4>
          <Releases
            releases={editions}
            have={have}
            chosen={current}
            verb="Use this"
            onUse={(release) => decide.mutate({ action: 'use', release })}
            busy={busy}
          />
          <ErrorNote error={decide.error} />
          <div className="foot">{back}</div>
        </div>
      )}
      {step === 'find' && (
        <div className="steps">
          <h4>Find the album</h4>
          <Correct album={album}>
            <div className="foot">{back}</div>
          </Correct>
        </div>
      )}
    </div>
  )
}

const matchedHow = {
  tags: 'Matched from tags',
  search: 'Matched by search',
  manual: 'Chosen by you',
}

const editionRange = (editions: Candidate[]) => {
  const sizes = editions.map((e) => e.tracks)
  const [low, high] = [Math.min(...sizes), Math.max(...sizes)]
  return low === high ? `${plural(low, 'track')}` : `between ${low} and ${high} tracks`
}

/** Why there is no release to show. */
function describe(match: Match) {
  if (match.state === 'rejected') return 'Marked as not being on MusicBrainz.'
  if (match.state === 'review') return 'Not sure which album this is. Choose one below.'
  if (match.state === 'unmatched') return 'Nothing suitable was found.'
  return match.enabled ? 'Waiting to be matched.' : 'Matching is off.'
}

/** Which release an album is, how that was decided, and the means to change it. */
export function AlbumMatch({
  album,
  known,
}: {
  album: { id: number; title: string; artist: string; cover_id: number | null; tracks: Track[] }
  /** What MusicBrainz knows of the album it is matched to. */
  known?: Release
}) {
  const [fixing, setFixing] = useState<'choose' | 'editions' | 'find' | null>(null)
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

  // Opens by itself while there is something to settle.
  const fold = useRef<HTMLDetailsElement>(null)
  const waiting = state === 'review' || state === 'unmatched'
  useEffect(() => {
    if (waiting && fold.current) fold.current.open = true
  }, [waiting])

  const match = query.data
  if (!match) return <ErrorNote error={query.error} />
  const matched = match.state === 'matched'
  // Which edition it is shows only when changing it, the current one first.
  const editions = (matched ? match.editions : match.candidates)
    .map((e) => ({ artist: '', ...e }))
    .sort(
      (a, b) =>
        Number(b.release_id === match.release_id) - Number(a.release_id === match.release_id),
    )
  const groupOnly = matched && !match.release_id && !!match.release_group_id
  const rejected = match.state === 'rejected'
  const unsettled = match.state === 'review' || match.state === 'unmatched'
  const begin = rejected ? 'find' : groupOnly ? 'editions' : 'choose'
  const opener = rejected
    ? 'Find it another way'
    : groupOnly
      ? 'Choose an edition'
      : matched
        ? 'Change the match'
        : 'Match it'
  return (
    <details className="part musicbrainz" ref={fold}>
      <summary>MusicBrainz</summary>
      {matched ? (
        <span className="badge">{matchedHow[match.source ?? 'search']}</span>
      ) : (
        <p>{describe(match)}</p>
      )}
      {groupOnly && (
        <>
          <div className="record">
            <Sleeve
              album={{
                title: match.group_title ?? album.title,
                cover_id: known?.cover_id ?? album.cover_id,
              }}
              size={250}
            />
            <div>
              <strong>{match.group_title}</strong>
              <span className="quiet">
                {[known?.artist || album.artist, known?.date?.slice(0, 4)].filter(Boolean).join(', ')}
              </span>
            </div>
          </div>
          <p>Edition not known. Upgrades compare your files with every edition.</p>
        </>
      )}
      {match.note && <p className="notice">{match.note}</p>}
      <ErrorNote error={decide.error} />
      {fixing || unsettled ? (
        <div className="panel">
          <Settle
            album={album}
            editions={editions}
            current={match.release_id}
            group={groupOnly ? match.release_group_id : null}
            start={begin}
            have={album.tracks.filter((t) => !t.video).length}
            heading={
              unsettled
                ? 'Which album is it?'
                : begin === 'choose'
                  ? 'Change the match'
                  : undefined
            }
            onClose={unsettled ? undefined : () => setFixing(null)}
          />
        </div>
      ) : (
        <div className="actions">
          {match.state === 'rejected' && (
            <button onClick={() => decide.mutate({ action: 'retry' })} disabled={decide.isPending}>
              Match again from the files
            </button>
          )}
          <button onClick={() => setFixing(begin)}>{opener}</button>
        </div>
      )}
    </details>
  )
}

function UnsettledAlbum({ album, rejected }: { album: Unsettled; rejected: boolean }) {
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
        {rejected ? (
          <>
            <p>Marked as not being on MusicBrainz.</p>
            <ErrorNote error={decide.error} />
            {!searching && (
              <div className="actions">
                <button onClick={() => setSearching(true)}>Find it another way</button>
                <button
                  onClick={() => decide.mutate({ action: 'retry' })}
                  disabled={decide.isPending}
                >
                  Match again from the files
                </button>
              </div>
            )}
            {searching && (
              <div className="panel">
                <h4>Find the album</h4>
                <Correct album={album}>
                  <button className="back" onClick={() => setSearching(false)}>
                    Cancel
                  </button>
                </Correct>
              </div>
            )}
          </>
        ) : (
          <>
            <p className="why">
              {album.candidates.length > 0
                ? 'It isn’t an exact match for any edition on MusicBrainz.'
                : 'Nothing suitable was found.'}
            </p>
            <Settle
              album={album}
              have={album.tracks}
              editions={album.candidates}
              summary={
                album.candidates.length > 0
                  ? `Your ${plural(album.tracks, 'track')}${album.year ? `, ${album.year}` : ''}. The editions have ${editionRange(album.candidates)}.`
                  : undefined
              }
            />
          </>
        )}
      </div>
    </li>
  )
}

export function Review() {
  useTitle('Review')
  const [pages, setPages] = useState([0])
  const [skipped, setSkipped] = useState([0])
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
      {status.data && status.data.rejected > 0 && (
        <section>
          <h2 className="divider">Marked as not on MusicBrainz</h2>
          <p className="quiet">
            Search for the album again, or let the app have another go from the files.
          </p>
          {skipped.map((after, i) => (
            <UnsettledPage
              key={after}
              rejected
              after={after}
              last={i === skipped.length - 1}
              more={(next) => setSkipped([...skipped, next])}
            />
          ))}
        </section>
      )}
    </div>
  )
}

function UnsettledPage({
  after,
  last,
  more,
  rejected = false,
}: {
  after: number
  last: boolean
  more: (after: number) => void
  rejected?: boolean
}) {
  const query = useQuery({
    queryKey: ['unsettled', rejected, after],
    queryFn: () => api<Unsettled[]>(`/matching/attention?after=${after}&rejected=${rejected}`),
  })
  if (query.error) return <ErrorNote error={query.error} />
  if (!query.data) return <Loading />
  if (query.data.length === 0 && after === 0) return rejected ? null : (
      <Empty title="Nothing to review">
        <p>Albums that MusicBrainz could not match with certainty show up here.</p>
      </Empty>
    )
  return (
    <>
      <ul className="unsettled-list">
        {query.data.map((a) => (
          <UnsettledAlbum key={a.id} album={a} rejected={rejected} />
        ))}
      </ul>
      {last && query.data.length === 20 && (
        <button onClick={() => more(query.data.at(-1)!.id)}>Show more</button>
      )}
    </>
  )
}
